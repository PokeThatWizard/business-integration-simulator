//! Local AMQP 0-9-1 adapter. One negotiated channel per connection.
#[path = "amqp_wire.rs"]
mod wire;
use crate::{
    actions::Failure,
    http::Runtime,
    instances::Ticket,
    messaging::{Binding, Exchange as Definition, Kind, Payload, Queue as QueueDef},
};
use amq_protocol::{
    frame::{AMQPContentHeader, AMQPFrame as Frame},
    protocol::{
        AMQPClass::{self, *},
        BasicProperties,
        basic::{self, AMQPMethod as B},
        channel::{self, AMQPMethod as Ch},
        confirm::{self, AMQPMethod as ConfirmMethod},
        connection::{self, AMQPMethod as C},
        exchange::{self, AMQPMethod as E},
        queue::{self, AMQPMethod as Q},
    },
    types::ShortString,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::Duration,
};
use tokio::{
    net::{
        TcpListener, TcpStream,
        tcp::{ReadHalf, WriteHalf},
    },
    time::{Instant, timeout},
};
use wire::{read_bounded, send};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const IO: Duration = Duration::from_secs(10);

pub async fn listen(
    listener: TcpListener,
    runtime: Weak<Runtime>,
    password: Option<String>,
    mut stop: tokio::sync::watch::Receiver<()>,
) {
    let slots = Arc::new(tokio::sync::Semaphore::new(64));
    let password = Arc::new(password);
    loop {
        let permit = tokio::select! { _=stop.changed()=>break,p=slots.clone().acquire_owned()=>p};
        let Ok(permit) = permit else {
            return;
        };
        let accepted = tokio::select! {_=stop.changed()=>break,r=listener.accept()=>r};
        let Ok((mut io, _)) = accepted else {
            break;
        };
        let Some(runtime) = runtime.upgrade() else {
            break;
        };
        let password = password.clone();
        let mut cancelled = stop.clone();
        tokio::spawn(async move {
            let _slot = permit;
            tokio::select! {_=cancelled.changed()=>{},_=session(&mut io,&runtime,password.as_deref())=>{}}
        });
    }
}
struct Peer<'a> {
    ticket: Ticket,
    session: u64,
    auth: Option<(&'a crate::access::Shared, &'a crate::access::User)>,
    runtime: &'a Runtime,
    instance: u64,
    frame_max: usize,
}
impl Drop for Peer<'_> {
    fn drop(&mut self) {
        let s = self.session;
        let _ = self
            .ticket
            .messaging(Some(s), "disconnect", "session", |b, now, _| {
                b.disconnect(s, now);
                Ok(())
            });
    }
}
impl Peer<'_> {
    fn authorized(&self) -> Result<()> {
        if let Some((_, u)) = self.auth {
            self.runtime
                .instances
                .authorize(self.instance, u, true)
                .map_err(|e| e.1)?;
        }
        self.ticket.live(self.session, false).map_err(|e| e.1)?;
        Ok(())
    }
}
async fn session(io: &mut TcpStream, runtime: &Runtime, password: Option<&str>) -> Result<()> {
    io.set_nodelay(true)?;
    let (key, id, heartbeat, frame_max) = timeout(IO, wire::handshake(io)).await??;
    let auth = if let Some(shared) = &runtime.shared {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-bis-key", key.parse()?);
        let user = shared.authenticate(&headers).map_err(|e| e.1)?;
        shared.admit(user).map_err(|e| e.1)?;
        runtime
            .instances
            .authorize(id, user, true)
            .map_err(|e| e.1)?;
        Some((shared, user))
    } else {
        if password != Some(key.as_str()) {
            return Err("invalid credentials".into());
        }
        None
    };
    let _slot = auth.map(|(_, u)| u.slots.try_acquire()).transpose()?;
    let ticket = runtime.instances.ticket(id).map_err(|e| e.1)?;
    let session = ticket
        .messaging(None, "connect", "session", |b, _, _| b.open())
        .map_err(|e| e.1)?;
    let mut peer = Peer {
        ticket,
        session,
        auth,
        runtime,
        instance: id,
        frame_max,
    };
    timeout(
        IO,
        send(
            io,
            Frame::Method(0, Connection(C::OpenOk(connection::OpenOk {}))),
        ),
    )
    .await??;
    let (mut reader, mut writer) = io.split();
    let mut state = SessionChannel::default();
    let mut timer = tokio::time::interval(Duration::from_millis(40));
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_beat = Instant::now();
    loop {
        // Keep a partially read frame alive across delivery and heartbeat ticks.
        let frame = {
            let duration = if heartbeat == 0 {
                120
            } else {
                u64::from(heartbeat) * 2
            };
            let pending = timeout(
                Duration::from_secs(duration),
                read_bounded(&mut reader, frame_max),
            );
            tokio::pin!(pending);
            loop {
                tokio::select! {
                    result=&mut pending=>break result??,
                    _=timer.tick()=>{
                        peer.authorized()?;
                        if heartbeat!=0 && last_beat.elapsed()>=Duration::from_millis(u64::from(heartbeat)*500){
                            timeout(IO,send(&mut writer,Frame::Heartbeat)).await??;
                            last_beat=Instant::now();
                        }
                        timeout(IO,state.dispatch(&peer,&mut writer)).await??;
                    }
                }
            }
        };
        peer.authorized()?;
        match frame {
            Frame::Heartbeat => continue,
            Frame::Method(0, Connection(C::Close(_))) => {
                return timeout(
                    IO,
                    send(
                        &mut writer,
                        Frame::Method(0, Connection(C::CloseOk(connection::CloseOk {}))),
                    ),
                )
                .await?;
            }
            Frame::Method(1, Channel(Ch::CloseOk(_))) if state.closing => {
                state.closing = false;
            }
            Frame::Method(1, _) | Frame::Header(1, _) | Frame::Body(1, _) if state.closing => {
                continue;
            }
            Frame::Method(1, Channel(Ch::Open(_))) if !state.open => {
                state.open = true;
                timeout(
                    IO,
                    send(&mut writer, method(Channel(Ch::OpenOk(channel::OpenOk {})))),
                )
                .await??;
            }
            Frame::Method(1, input) if state.open => {
                if let Some((shared, u)) = auth {
                    shared.admit(u).map_err(|e| e.1)?;
                }
                timeout(IO, state.handle(&mut peer, &mut reader, &mut writer, input)).await??;
            }
            _ => return Err("invalid frame or channel".into()),
        }
    }
}

fn method(m: AMQPClass) -> Frame {
    Frame::Method(1, m)
}
#[derive(Default)]
struct SessionChannel {
    open: bool,
    closing: bool,
    confirms: bool,
    published: u64,
    credit: usize,
    consumer: Option<(String, ShortString, bool)>,
    tag: u64,
    outstanding: BTreeMap<u64, u64>,
}
impl SessionChannel {
    async fn handle(
        &mut self,
        peer: &mut Peer<'_>,
        reader: &mut ReadHalf<'_>,
        out: &mut WriteHalf<'_>,
        input: AMQPClass,
    ) -> Result<()> {
        let class_id = input.get_amqp_class_id();
        let method_id = input.get_amqp_method_id();
        let s = peer.session;
        let t = &peer.ticket;
        let reply: std::result::Result<Option<AMQPClass>, Failure> = match input {
            Channel(Ch::Close(_)) => Ok(Some(Channel(Ch::CloseOk(channel::CloseOk {})))),
            Exchange(E::Declare(d))
                if !d.nowait && !d.auto_delete && !d.internal && d.arguments.inner().is_empty() =>
            {
                let name = d.exchange.as_str();
                t.messaging(Some(s), "exchange", name, |b, _, db| {
                    if d.passive {
                        return if b.exists(name) {
                            Ok(())
                        } else {
                            Err(Failure(404, "exchange_missing"))
                        };
                    }
                    let kind = match d.kind.as_str() {
                        "direct" => Kind::Direct,
                        "fanout" => Kind::Fanout,
                        _ => return Err(Failure(540, "unsupported_exchange")),
                    };
                    b.exchange(
                        name,
                        Definition {
                            kind,
                            durable: d.durable,
                        },
                        db,
                    )
                })
                .map(|_| Some(Exchange(E::DeclareOk(exchange::DeclareOk {}))))
            }
            Queue(Q::Declare(d))
                if !d.nowait
                    && d.arguments.inner().is_empty()
                    && (d.passive || (!d.auto_delete && !d.exclusive)) =>
            {
                let name = d.queue.as_str();
                t.messaging(Some(s), "queue", name, |b, now, db| {
                    if !d.passive {
                        b.queue(
                            name,
                            QueueDef {
                                durable: d.durable,
                                capacity: 64,
                            },
                            db,
                        )?;
                    }
                    b.counts(name, now)
                })
                .map(|(message_count, consumer_count)| {
                    Some(Queue(Q::DeclareOk(queue::DeclareOk {
                        queue: d.queue,
                        message_count,
                        consumer_count,
                    })))
                })
            }
            Queue(Q::Bind(d)) if !d.nowait && d.arguments.inner().is_empty() => t
                .messaging(Some(s), "bind", d.queue.as_str(), |b, _, _| {
                    b.bind(
                        Binding {
                            exchange: d.exchange.to_string(),
                            queue: d.queue.to_string(),
                            key: d.routing_key.to_string(),
                        },
                        false,
                    )
                })
                .map(|_| Some(Queue(Q::BindOk(queue::BindOk {})))),
            Queue(Q::Unbind(d)) if d.arguments.inner().is_empty() => t
                .messaging(Some(s), "unbind", d.queue.as_str(), |b, _, _| {
                    b.bind(
                        Binding {
                            exchange: d.exchange.to_string(),
                            queue: d.queue.to_string(),
                            key: d.routing_key.to_string(),
                        },
                        true,
                    )
                })
                .map(|_| Some(Queue(Q::UnbindOk(queue::UnbindOk {})))),
            Confirm(ConfirmMethod::Select(c)) if !c.nowait => {
                self.confirms = true;
                Ok(Some(Confirm(ConfirmMethod::SelectOk(confirm::SelectOk {}))))
            }
            Basic(B::Publish(p)) if !p.immediate => {
                let data = publication(reader, &p, peer.frame_max).await?;
                peer.authorized()?;
                if self.confirms {
                    self.published = self.published.checked_add(1).ok_or("confirm overflow")?;
                }
                let routed = t.messaging_result(
                    Some(s),
                    |n| if *n == 0 { "unroutable" } else { "published" },
                    p.exchange.as_str(),
                    |b, _, _| b.publish(data.clone()),
                );
                match routed {
                    Ok(n) => {
                        if n == 0 && p.mandatory {
                            send(
                                out,
                                method(Basic(B::Return(basic::Return {
                                    reply_code: 312,
                                    reply_text: "NO_ROUTE".into(),
                                    exchange: p.exchange,
                                    routing_key: p.routing_key,
                                }))),
                            )
                            .await?;
                            content(out, &data, peer.frame_max).await?;
                        }
                        Ok(self.confirms.then_some(Basic(B::Ack(basic::Ack {
                            delivery_tag: self.published,
                            multiple: false,
                        }))))
                    }
                    Err(Failure(507, _)) if self.confirms => {
                        Ok(Some(Basic(B::Nack(basic::Nack {
                            delivery_tag: self.published,
                            multiple: false,
                            requeue: false,
                        }))))
                    }
                    Err(e) => Err(e),
                }
            }
            Basic(B::Qos(q)) if !q.global && self.consumer.is_none() && q.prefetch_count <= 256 => {
                self.credit = q.prefetch_count.into();
                Ok(Some(Basic(B::QosOk(basic::QosOk {}))))
            }
            Basic(B::Consume(c))
                if self.consumer.is_none()
                    && !c.nowait
                    && !c.exclusive
                    && !c.no_local
                    && c.arguments.inner().is_empty() =>
            {
                let name = c.queue.as_str();
                let credit = if self.credit == 0 { 256 } else { self.credit };
                t.messaging(Some(s), "consume", name, |b, _, _| {
                    b.subscribe(s, name, credit)
                })
                .map(|_| {
                    let tag = if c.consumer_tag.as_str().is_empty() {
                        format!("bis-{s}").into()
                    } else {
                        c.consumer_tag
                    };
                    self.consumer = Some((name.into(), tag.clone(), c.no_ack));
                    Some(Basic(B::ConsumeOk(basic::ConsumeOk { consumer_tag: tag })))
                })
            }
            Basic(B::Cancel(c))
                if !c.nowait
                    && self
                        .consumer
                        .as_ref()
                        .is_some_and(|(_, tag, _)| *tag == c.consumer_tag) =>
            {
                t.messaging(Some(s), "cancel", "consumer", |b, _, _| {
                    b.cancel(s);
                    Ok(())
                })
                .map(|_| {
                    self.consumer = None;
                    Some(Basic(B::CancelOk(basic::CancelOk {
                        consumer_tag: c.consumer_tag,
                    })))
                })
            }
            Basic(B::Ack(a)) => self.settle(peer, a.delivery_tag, a.multiple, None),
            Basic(B::Nack(a)) => self.settle(peer, a.delivery_tag, a.multiple, Some(a.requeue)),
            Basic(B::Reject(a)) => self.settle(peer, a.delivery_tag, false, Some(a.requeue)),
            _ => Err(Failure(540, "unsupported_method")),
        };
        if reply.is_err() || matches!(reply, Ok(Some(Channel(Ch::CloseOk(_))))) {
            peer.session = t
                .messaging(Some(s), "channel_closed", "session", |b, now, _| {
                    b.disconnect(s, now);
                    b.open()
                })
                .map_err(|e| e.1)?;
            *self = Self {
                closing: reply.is_err(),
                ..Default::default()
            };
        }
        let m = match reply {
            Ok(Some(m)) => m,
            Ok(None) => return Ok(()),
            Err(Failure(code, msg)) => Channel(Ch::Close(channel::Close {
                reply_code: match code {
                    404 => 404,
                    540 => 540,
                    _ => 406,
                },
                reply_text: msg.into(),
                class_id,
                method_id,
            })),
        };
        send(out, method(m)).await
    }

    fn settle(
        &mut self,
        p: &Peer<'_>,
        tag: u64,
        multiple: bool,
        nack: Option<bool>,
    ) -> std::result::Result<Option<AMQPClass>, Failure> {
        let all = multiple && tag == 0;
        if !all && !self.outstanding.contains_key(&tag) {
            return Err(Failure(409, "unknown_delivery_tag"));
        }
        let ids = self
            .outstanding
            .iter()
            .filter(|(k, _)| all || **k == tag || multiple && **k < tag)
            .map(|(_, v)| *v)
            .collect::<Vec<_>>();
        let label = match nack {
            None => "ack",
            Some(true) => "requeue",
            Some(false) => "reject",
        };
        p.ticket
            .messaging(Some(p.session), label, "consumer", |b, now, _| {
                b.settle(p.session, &ids, nack, now)
            })?;
        self.outstanding
            .retain(|k, _| !(all || *k == tag || multiple && *k < tag));
        Ok(None)
    }
    async fn dispatch(&mut self, p: &Peer<'_>, out: &mut WriteHalf<'_>) -> Result<()> {
        let Some((q, consumer, auto)) = &self.consumer else {
            return Ok(());
        };
        let s = p.session;
        if !p.ticket.live(s, true).map_err(|e| e.1)? {
            return Ok(());
        }
        let Some(item) = p
            .ticket
            .messaging(Some(s), "delivery", q, |b, now, _| {
                Ok(b.deliver(s, now, *auto))
            })
            .map_err(|e| e.1)?
        else {
            return Ok(());
        };
        self.tag = self.tag.checked_add(1).ok_or("tag overflow")?;
        if !auto {
            self.outstanding.insert(self.tag, item.id);
        }
        p.authorized()?;
        let data = &item.payload;
        send(
            out,
            method(Basic(B::Deliver(basic::Deliver {
                consumer_tag: consumer.clone(),
                delivery_tag: self.tag,
                redelivered: item.attempt > 1,
                exchange: data.exchange.clone().into(),
                routing_key: data.key.clone().into(),
            }))),
        )
        .await?;
        content(out, data, p.frame_max).await
    }
}
async fn content(out: &mut WriteHalf<'_>, data: &Payload, frame_max: usize) -> Result<()> {
    let header = if data.header.is_empty() {
        let properties = BasicProperties::default()
            .with_content_type("application/json".into())
            .with_delivery_mode(2)
            .with_message_id(data.message_id.clone().into())
            .with_correlation_id(data.correlation_id.clone().into());
        Frame::Header(
            1,
            AMQPContentHeader {
                class_id: basic::CLASS_ID,
                body_size: data.body.len() as u64,
                properties,
            },
        )
    } else {
        wire::decode(&data.header)?
    };
    if data.header.len() > frame_max {
        return Err("header exceeds negotiated frame size".into());
    }
    send(out, header).await?;
    for chunk in data.body.chunks(frame_max - 8) {
        send(out, Frame::Body(1, chunk.to_vec())).await?;
    }
    Ok(())
}
async fn publication(
    io: &mut ReadHalf<'_>,
    p: &basic::Publish,
    frame_max: usize,
) -> Result<Payload> {
    let header = read_bounded(io, frame_max).await?;
    let Frame::Header(1, ref content) = header else {
        return Err("missing header".into());
    };
    if content.class_id != basic::CLASS_ID || content.body_size > crate::MAX_BYTES as u64 {
        return Err("invalid content".into());
    }
    let props = &content.properties;
    if props.expiration().is_some() || props.delivery_mode().is_some_and(|m| m != 1 && m != 2) {
        return Err("unsupported properties".into());
    }
    let size = usize::try_from(content.body_size)?;
    let mut body = Vec::with_capacity(size);
    while body.len() < size {
        match read_bounded(io, frame_max).await? {
            Frame::Heartbeat => continue,
            Frame::Body(1, chunk) if !chunk.is_empty() && chunk.len() <= size - body.len() => {
                body.extend(chunk)
            }
            _ => return Err("invalid fragment".into()),
        }
    }
    Ok(Payload {
        exchange: p.exchange.to_string(),
        key: p.routing_key.to_string(),
        body,
        header: wire::encode(&header)?,
        persistent: *props.delivery_mode() == Some(2),
        correlation_id: props
            .correlation_id()
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        message_id: props
            .message_id()
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
    })
}
