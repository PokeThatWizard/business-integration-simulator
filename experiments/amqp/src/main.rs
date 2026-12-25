mod store;
mod wire;

use amq_protocol::{
    frame::AMQPFrame as Frame,
    protocol::{
        AMQPClass::{self, *},
        basic::{self, AMQPMethod as B},
        channel::{self, AMQPMethod as Ch},
        confirm::{self, AMQPMethod as ConfirmMethod},
        connection::{self, AMQPMethod as C},
        exchange::{self, AMQPMethod as E},
        queue::{self, AMQPMethod as Q},
    },
    types::ShortString,
};
use std::{net::Ipv4Addr, time::Duration};
use store::Store;
use tokio::{
    net::{TcpListener, TcpStream},
    time::timeout,
};
use wire::{read, send};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let password = std::env::var("PROBE_PASSWORD")?;
    if password.len() < 24 || password.len() > 128 {
        return Err("supply a disposable probe password".into());
    }
    let path = std::env::args_os()
        .nth(1)
        .ok_or("missing disposable SQLite path")?;
    let path = std::path::Path::new(&path);
    std::fs::File::create_new(path)?;
    let store = Store::open(path)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    println!("{}", listener.local_addr()?.port());
    loop {
        let (mut socket, _) = listener.accept().await?;
        socket.set_nodelay(true)?;
        match timeout(
            Duration::from_secs(10),
            session(&mut socket, &store, &password),
        )
        .await
        {
            Err(_) => eprintln!("proof session timed out"),
            Ok(Err(err)) => eprintln!("proof session: {err}"),
            Ok(Ok(())) => {}
        }
    }
}

#[derive(Default)]
struct SessionChannel {
    confirms: bool,
    published: u64,
    prefetch_one: bool,
    consumer: Option<ShortString>,
    delivery_tag: u64,
    outstanding: bool,
}

fn method(value: AMQPClass) -> Frame {
    Frame::Method(1, value)
}

async fn session(io: &mut TcpStream, db: &Store, password: &str) -> Result<()> {
    wire::handshake(io, password).await?;
    let mut active = None;
    let mut closing = false;
    loop {
        let response = match read(io).await? {
            Frame::Method(0, Connection(C::Close(_))) => {
                return send(
                    io,
                    Frame::Method(0, Connection(C::CloseOk(connection::CloseOk {}))),
                )
                .await;
            }
            Frame::Method(1, AMQPClass::Channel(Ch::CloseOk(_))) if closing => {
                closing = false;
                continue;
            }
            // A pipelined command can arrive before the peer sees channel.close.
            // Discard it without executing it or tearing down the entire connection.
            Frame::Method(1, _) | Frame::Header(1, _) | Frame::Body(1, _) if closing => continue,
            Frame::Method(1, AMQPClass::Channel(Ch::Open(_))) if active.is_none() && !closing => {
                active = Some(SessionChannel::default());
                AMQPClass::Channel(Ch::OpenOk(channel::OpenOk {}))
            }
            Frame::Method(1, AMQPClass::Channel(Ch::Close(_))) if active.take().is_some() => {
                AMQPClass::Channel(Ch::CloseOk(channel::CloseOk {}))
            }
            Frame::Method(1, input) if active.is_some() => {
                let state = active.as_mut().ok_or("channel closed")?;
                let class_id = input.get_amqp_class_id();
                let method_id = input.get_amqp_method_id();
                match state.handle(io, db, input).await? {
                    Reply::Send(value) => value,
                    Reply::None => {
                        state.dispatch(io, db).await?;
                        continue;
                    }
                    Reply::Close(reply_code) => {
                        active = None;
                        closing = true;
                        AMQPClass::Channel(Ch::Close(channel::Close {
                            reply_code,
                            reply_text: "unsupported or conflicting operation".into(),
                            class_id,
                            method_id,
                        }))
                    }
                }
            }
            _ => return Err("unexpected frame or channel".into()),
        };
        send(io, method(response)).await?;
        if let Some(state) = &mut active {
            state.dispatch(io, db).await?;
        }
    }
}

enum Reply {
    Send(AMQPClass),
    Close(u16),
    None,
}

impl SessionChannel {
    async fn handle(&mut self, io: &mut TcpStream, db: &Store, input: AMQPClass) -> Result<Reply> {
        let value = match input {
            Exchange(E::Declare(d))
                if !d.nowait
                    && !d.passive
                    && !d.auto_delete
                    && !d.internal
                    && d.arguments.inner().is_empty()
                    && !d.exchange.as_str().is_empty() =>
            {
                if !d.durable || d.kind.as_str() != "direct" {
                    return Ok(Reply::Close(
                        if db.name("exchange")?.as_deref() == Some(d.exchange.as_str()) {
                            406
                        } else {
                            540
                        },
                    ));
                }
                db.declare("exchange", d.exchange.as_str())?;
                Exchange(E::DeclareOk(exchange::DeclareOk {}))
            }
            Queue(Q::Declare(d))
                if !d.nowait && !d.queue.as_str().is_empty() && d.arguments.inner().is_empty() =>
            {
                if d.passive {
                    if db.name("queue")?.as_deref() != Some(d.queue.as_str()) {
                        return Ok(Reply::Close(404));
                    }
                } else {
                    if !d.durable || d.exclusive || d.auto_delete {
                        return Ok(Reply::Close(406));
                    }
                    db.declare("queue", d.queue.as_str())?;
                }
                Queue(Q::DeclareOk(queue::DeclareOk {
                    queue: d.queue,
                    message_count: db
                        .count()?
                        .checked_sub(u32::from(self.outstanding))
                        .ok_or("invalid queue state")?,
                    consumer_count: u32::from(self.consumer.is_some()),
                }))
            }
            Queue(Q::Bind(b))
                if !b.nowait
                    && b.arguments.inner().is_empty()
                    && db.name("queue")?.as_deref() == Some(b.queue.as_str())
                    && db.name("exchange")?.as_deref() == Some(b.exchange.as_str()) =>
            {
                db.declare("key", b.routing_key.as_str())?;
                Queue(Q::BindOk(queue::BindOk {}))
            }
            Confirm(ConfirmMethod::Select(s)) if !s.nowait => {
                self.confirms = true;
                Confirm(ConfirmMethod::SelectOk(confirm::SelectOk {}))
            }
            Basic(B::Publish(p))
                if self.confirms
                    && !p.immediate
                    && db.name("exchange")?.as_deref() == Some(p.exchange.as_str())
                    && db.name("key")?.as_deref() == Some(p.routing_key.as_str()) =>
            {
                let tag = self.published.checked_add(1).ok_or("confirm overflow")?;
                publish(io, db).await?;
                self.published = tag;
                Basic(B::Ack(basic::Ack {
                    delivery_tag: tag,
                    multiple: false,
                }))
            }
            Basic(B::Qos(q)) if q.prefetch_count == 1 && !q.global => {
                self.prefetch_one = true;
                Basic(B::QosOk(basic::QosOk {}))
            }
            Basic(B::Consume(c))
                if self.prefetch_one
                    && self.consumer.is_none()
                    && !c.no_ack
                    && !c.exclusive
                    && !c.nowait
                    && !c.no_local
                    && c.arguments.inner().is_empty()
                    && db.name("queue")?.as_deref() == Some(c.queue.as_str()) =>
            {
                let tag = if c.consumer_tag.as_str().is_empty() {
                    "bis-1".into()
                } else {
                    c.consumer_tag
                };
                self.consumer = Some(tag.clone());
                Basic(B::ConsumeOk(basic::ConsumeOk { consumer_tag: tag }))
            }
            Basic(B::Cancel(c)) if !c.nowait && self.consumer.as_ref() == Some(&c.consumer_tag) => {
                self.consumer = None;
                Basic(B::CancelOk(basic::CancelOk {
                    consumer_tag: c.consumer_tag,
                }))
            }
            Basic(B::Ack(a)) => return self.settle(db, a.delivery_tag, a.multiple, false),
            Basic(B::Nack(n)) => return self.settle(db, n.delivery_tag, n.multiple, n.requeue),
            _ => return Ok(Reply::Close(540)),
        };
        Ok(Reply::Send(value))
    }

    fn settle(&mut self, db: &Store, tag: u64, multiple: bool, requeue: bool) -> Result<Reply> {
        // Prefetch one means a cumulative acknowledgement covers at most one copy.
        if multiple && tag == 0 && !self.outstanding {
            return Ok(Reply::None);
        }
        if !self.outstanding || (tag != self.delivery_tag && !(multiple && tag == 0)) {
            return Ok(Reply::Close(406));
        }
        if !requeue {
            db.acknowledge()?;
        }
        self.outstanding = false;
        Ok(Reply::None)
    }

    async fn dispatch(&mut self, io: &mut TcpStream, db: &Store) -> Result<()> {
        let Some(tag) = &self.consumer else {
            return Ok(());
        };
        if self.outstanding {
            return Ok(());
        }
        let Some(item) = db.next()? else {
            return Ok(());
        };
        self.delivery_tag = self
            .delivery_tag
            .checked_add(1)
            .ok_or("delivery overflow")?;
        self.outstanding = true;
        let delivery = basic::Deliver {
            consumer_tag: tag.clone(),
            delivery_tag: self.delivery_tag,
            redelivered: item.attempts > 1,
            exchange: db.name("exchange")?.ok_or("missing exchange")?.into(),
            routing_key: db.name("key")?.ok_or("missing binding")?.into(),
        };
        send(io, method(Basic(B::Deliver(delivery)))).await?;
        send(io, wire::decode(&item.header)?).await?;
        for chunk in item.body.chunks(wire::MAX_FRAME - 8) {
            send(io, Frame::Body(1, chunk.to_vec())).await?;
        }
        Ok(())
    }
}

async fn publish(io: &mut TcpStream, db: &Store) -> Result<()> {
    let header = read(io).await?;
    let Frame::Header(1, ref content) = header else {
        return Err("missing header".into());
    };
    if content.class_id != basic::CLASS_ID
        || content.body_size > 1_048_576
        || *content.properties.delivery_mode() != Some(2)
    {
        return Err("expected bounded persistent content".into());
    }
    let size = usize::try_from(content.body_size)?;
    let mut bytes = Vec::with_capacity(size);
    while bytes.len() < size {
        let Frame::Body(1, chunk) = read(io).await? else {
            return Err("missing body".into());
        };
        if chunk.is_empty() || chunk.len() > size - bytes.len() {
            return Err("invalid fragment".into());
        }
        bytes.extend(chunk);
    }
    db.publish(&wire::encode(&header)?, &bytes)
}
