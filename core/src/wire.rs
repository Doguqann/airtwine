//! Length-prefixed Protobuf on a byte stream.

use std::time::Duration;

use prost::Message;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    time::timeout,
};

/// Enough for a large clipboard, small enough that a broken peer cannot fill the memory.
pub const MAX_MESSAGE: usize = 1024 * 1024 + 4096;
const PATIENCE: Duration = Duration::from_secs(10);

pub async fn write(
    to: &mut (impl AsyncWrite + Unpin),
    message: &impl Message,
) -> anyhow::Result<()> {
    let length = message.encoded_len();
    anyhow::ensure!(
        length <= MAX_MESSAGE,
        "message of {length} bytes is too long"
    );
    let mut bytes = Vec::with_capacity(4 + length);
    bytes.extend((length as u32).to_be_bytes());
    message.encode(&mut bytes)?;
    to.write_all(&bytes).await?;
    Ok(())
}

/// Gives up after 10 s of silence.
pub async fn read<M: Message + Default>(from: &mut (impl AsyncRead + Unpin)) -> anyhow::Result<M> {
    timeout(PATIENCE, read_patiently(from)).await?
}

/// For answers that wait for a person.
pub async fn read_patiently<M: Message + Default>(
    from: &mut (impl AsyncRead + Unpin),
) -> anyhow::Result<M> {
    let length = from.read_u32().await? as usize;
    anyhow::ensure!(
        length <= MAX_MESSAGE,
        "message of {length} bytes is too long"
    );
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).await?;
    Ok(M::decode(&bytes[..])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::Clipboard;

    #[tokio::test]
    async fn keeps_messages_apart() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let texts = ["", "Ağaç", &"x".repeat(5000)].map(|t| Clipboard {
            text: t.to_owned(),
            auto: false,
        });
        let sent = texts.clone();
        tokio::spawn(async move {
            for message in &sent {
                write(&mut a, message).await.unwrap();
            }
        });
        for expected in texts {
            assert_eq!(read::<Clipboard>(&mut b).await.unwrap(), expected);
        }
        assert!(read::<Clipboard>(&mut b).await.is_err(), "stream ended");
    }

    #[tokio::test]
    async fn refuses_an_absurd_length() {
        let bytes = [0xff; 16];
        assert!(read::<Clipboard>(&mut &bytes[..]).await.is_err());
        let huge = Clipboard {
            text: "x".repeat(MAX_MESSAGE),
            auto: false,
        };
        assert!(write(&mut tokio::io::sink(), &huge).await.is_err());
    }
}
