use super::Result;
use amq_protocol::{
    frame::{AMQPFrame as Frame, WriteContext, gen_frame, parse_frame},
    protocol::{
        AMQPClass::Connection,
        connection::{self, AMQPMethod as C},
    },
    types::{AMQPValue, FieldTable},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_FRAME: usize = 131_072;
const HEADER: &[u8; 8] = b"AMQP\0\0\x09\x01";

pub fn encode(frame: &Frame) -> Result<Vec<u8>> {
    let (bytes, _) = gen_frame(frame)(WriteContext::from(Vec::new()))
        .map_err(|_| "invalid output frame")?
        .into_inner();
    if bytes.len() > MAX_FRAME {
        return Err("oversized output".into());
    }
    Ok(bytes)
}

pub fn decode(bytes: &[u8]) -> Result<Frame> {
    let (rest, frame) = parse_frame(bytes).map_err(|_| "malformed frame")?;
    if !rest.is_empty() || frame.validate().is_err() {
        return Err("invalid length or channel".into());
    }
    Ok(frame)
}

pub async fn read(input: &mut (impl AsyncRead + Unpin)) -> Result<Frame> {
    read_bounded(input, MAX_FRAME).await
}

pub async fn read_bounded(input: &mut (impl AsyncRead + Unpin), limit: usize) -> Result<Frame> {
    let mut prefix = [0; 7];
    input.read_exact(&mut prefix).await?;
    let size = u32::from_be_bytes(prefix[3..].try_into()?) as usize;
    if size > limit - 8 {
        return Err("oversized frame".into());
    }
    let mut bytes = vec![0; size + 8];
    bytes[..7].copy_from_slice(&prefix);
    input.read_exact(&mut bytes[7..]).await?;
    decode(&bytes)
}

pub async fn send(output: &mut (impl AsyncWrite + Unpin), frame: Frame) -> Result<()> {
    output.write_all(&encode(&frame)?).await?;
    Ok(())
}

pub async fn handshake(
    io: &mut (impl AsyncRead + AsyncWrite + Unpin),
) -> Result<(String, u64, u16, usize)> {
    let mut header = [0; 8];
    io.read_exact(&mut header).await?;
    if &header != HEADER {
        io.write_all(HEADER).await?;
        return Err("unsupported protocol".into());
    }
    let mut capabilities = FieldTable::default();
    capabilities.insert("publisher_confirms".into(), AMQPValue::Boolean(true));
    capabilities.insert("basic.nack".into(), AMQPValue::Boolean(true));
    let mut properties = FieldTable::default();
    properties.insert("capabilities".into(), AMQPValue::FieldTable(capabilities));
    let method = |value| Frame::Method(0, Connection(value));
    send(
        io,
        method(C::Start(connection::Start {
            version_major: 0,
            version_minor: 9,
            server_properties: properties,
            mechanisms: "PLAIN".into(),
            locales: "en_US".into(),
        })),
    )
    .await?;
    let password = match read(io).await? {
        Frame::Method(0, Connection(C::StartOk(auth))) if auth.mechanism.as_str() == "PLAIN" => {
            let value = auth
                .response
                .as_bytes()
                .strip_prefix(b"\0bis\0")
                .ok_or("invalid authentication")?;
            if value.len() > 128 {
                return Err("invalid authentication".into());
            }
            std::str::from_utf8(value)?.to_owned()
        }
        _ => return Err("invalid authentication".into()),
    };
    send(
        io,
        method(C::Tune(connection::Tune {
            channel_max: 1,
            frame_max: MAX_FRAME as u32,
            heartbeat: 30,
        })),
    )
    .await?;
    let (heartbeat, frame_max) = match read(io).await? {
        Frame::Method(0, Connection(C::TuneOk(t)))
            if t.channel_max == 1
                && (4096..=MAX_FRAME as u32).contains(&t.frame_max)
                && t.heartbeat <= 30 =>
        {
            (t.heartbeat, t.frame_max as usize)
        }
        _ => return Err("unsupported tuning".into()),
    };
    match read(io).await? {
        Frame::Method(0, Connection(C::Open(o))) => Ok((
            password,
            o.virtual_host.as_str().parse()?,
            heartbeat,
            frame_max,
        )),
        _ => Err("invalid vhost".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[tokio::test]
    async fn fragmented_frame_and_invalid_envelopes() {
        let (mut client, mut server) = duplex(1);
        let bytes = encode(&Frame::Body(1, vec![42])).unwrap();
        let (written, parsed) = tokio::join!(client.write_all(&bytes), read(&mut server));
        written.unwrap();
        assert_eq!(parsed.unwrap(), Frame::Body(1, vec![42]));
        for bytes in [
            &[3, 0, 1, 255, 255, 255, 255][..], // reject before reading payload
            &[3, 0, 0, 0, 0, 0, 1, 42, 206],    // invalid channel
            &[3, 0, 1, 0, 0, 0, 1, 42, 0],      // invalid end
            &[3, 0, 1, 0, 0, 0, 2, 42],         // truncated
        ] {
            assert!(read(&mut &bytes[..]).await.is_err());
        }
    }
}
