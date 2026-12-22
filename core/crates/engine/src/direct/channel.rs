//! An encrypted channel over any stream. It proves nobody's identity: `prove` does that
//! inside it, with proofs tied to this channel's hash.
use std::sync::Arc;

use anyhow::{Result, anyhow};
use snow::StatelessTransportState;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadHalf, WriteHalf};

use super::prove::{Message, Refusal};

const MAGIC: [u8; 4] = *b"RMVD";
/// The version of everything in `contracts/direct.md`.
pub const VERSION: u8 = 1;
const HEADER: [u8; 5] = [MAGIC[0], MAGIC[1], MAGIC[2], MAGIC[3], VERSION];
const PATTERN: &str = "Noise_NN_25519_ChaChaPoly_SHA512";
/// What an encrypted frame adds to its text.
const TAG: usize = 16;
/// The most text one frame holds.
const MOST: usize = u16::MAX as usize - TAG;

pub struct Channel<S> {
    pub(super) stream: S,
    noise: Arc<StatelessTransportState>,
    hash: Vec<u8>,
    sent: u64,
    received: u64,
}

async fn write_frame(stream: &mut (impl AsyncWrite + Unpin), before: &[u8], frame: &[u8]) -> Result<()> {
    let mut all = Vec::with_capacity(before.len() + 2 + frame.len());
    all.extend_from_slice(before);
    all.extend_from_slice(&u16::try_from(frame.len())?.to_be_bytes());
    all.extend_from_slice(frame);
    stream.write_all(&all).await?;
    stream.flush().await?;
    Ok(())
}

async fn read_frame(stream: &mut (impl AsyncRead + Unpin)) -> Result<Vec<u8>> {
    let length = stream.read_u16().await?;
    let mut frame = vec![0; usize::from(length)];
    stream.read_exact(&mut frame).await?;
    Ok(frame)
}

async fn read_header(stream: &mut (impl AsyncRead + Unpin)) -> Result<(), Refusal> {
    let mut header = [0; HEADER.len()];
    stream.read_exact(&mut header).await.map_err(|_| Refusal::Broken)?;
    match header {
        HEADER => Ok(()),
        [a, b, c, d, version] if [a, b, c, d] == MAGIC => Err(if version < VERSION { Refusal::Older } else { Refusal::Newer }),
        _ => Err(Refusal::Broken),
    }
}

async fn write_message(
    stream: &mut (impl AsyncWrite + Unpin),
    noise: &StatelessTransportState,
    nonce: &mut u64,
    text: &[u8],
) -> Result<()> {
    if text.len() > MOST {
        return Err(anyhow!("a message of {} bytes is too long", text.len()));
    }
    let mut frame = vec![0; text.len() + TAG];
    let length = noise.write_message(*nonce, text, &mut frame)?;
    // Counted before it is sent: a number is never used for two messages.
    *nonce += 1;
    write_frame(stream, &[], &frame[..length]).await
}

async fn read_message(stream: &mut (impl AsyncRead + Unpin), noise: &StatelessTransportState, nonce: &mut u64) -> Result<Vec<u8>> {
    let frame = read_frame(stream).await?;
    let mut text = vec![0; frame.len()];
    let length = noise.read_message(*nonce, &frame, &mut text)?;
    *nonce += 1;
    text.truncate(length);
    Ok(text)
}

impl<S: AsyncRead + AsyncWrite + Unpin> Channel<S> {
    /// The end that calls.
    pub async fn call(mut stream: S) -> Result<Self, Refusal> {
        let broken = |_| Refusal::Broken;
        let mut noise = builder().build_initiator().map_err(broken)?;
        let mut buffer = [0; 256];
        let length = noise.write_message(&[], &mut buffer).map_err(broken)?;
        write_frame(&mut stream, &HEADER, &buffer[..length]).await.map_err(|_| Refusal::Broken)?;
        read_header(&mut stream).await?;
        let answer = read_frame(&mut stream).await.map_err(|_| Refusal::Broken)?;
        noise.read_message(&answer, &mut buffer).map_err(broken)?;
        Self::ready(stream, noise)
    }

    /// The end that is called.
    pub async fn answer(mut stream: S) -> Result<Self, Refusal> {
        let broken = |_| Refusal::Broken;
        if let Err(refusal) = read_header(&mut stream).await {
            // Say the own version, so that the other side can tell which one is older.
            if matches!(refusal, Refusal::Older | Refusal::Newer) {
                let _ = stream.write_all(&HEADER).await;
                let _ = stream.flush().await;
            }
            return Err(refusal);
        }
        let mut noise = builder().build_responder().map_err(broken)?;
        let first = read_frame(&mut stream).await.map_err(|_| Refusal::Broken)?;
        let mut buffer = [0; 256];
        noise.read_message(&first, &mut buffer).map_err(broken)?;
        let length = noise.write_message(&[], &mut buffer).map_err(broken)?;
        write_frame(&mut stream, &HEADER, &buffer[..length]).await.map_err(|_| Refusal::Broken)?;
        Self::ready(stream, noise)
    }

    fn ready(stream: S, noise: snow::HandshakeState) -> Result<Self, Refusal> {
        let hash = noise.get_handshake_hash().to_vec();
        let noise = Arc::new(noise.into_stateless_transport_mode().map_err(|_| Refusal::Broken)?);
        Ok(Channel { stream, noise, hash, sent: 0, received: 0 })
    }

    /// Names this one channel. Both ends have the same, and no other channel has it.
    pub fn hash(&self) -> &[u8] {
        &self.hash
    }

    pub async fn send(&mut self, text: &[u8]) -> Result<()> {
        write_message(&mut self.stream, &self.noise, &mut self.sent, text).await
    }

    pub async fn receive(&mut self) -> Result<Vec<u8>> {
        read_message(&mut self.stream, &self.noise, &mut self.received).await
    }

    pub async fn say(&mut self, message: &Message) -> Result<(), Refusal> {
        let text = serde_json::to_vec(message).map_err(|_| Refusal::Broken)?;
        self.send(&text).await.map_err(|_| Refusal::Broken)
    }

    /// The next message. A refusal of the other end is an error here.
    pub async fn message(&mut self) -> Result<Message, Refusal> {
        let text = self.receive().await.map_err(|_| Refusal::Broken)?;
        match serde_json::from_slice(&text).map_err(|_| Refusal::Broken)? {
            Message::Refused { code, wait } => Err(Refusal::said(&code, wait)),
            message => Ok(message),
        }
    }

    /// Two halves, so that a session can send and receive at once.
    pub fn split(self) -> (Sender<S>, Receiver<S>) {
        let (read, write) = tokio::io::split(self.stream);
        (
            Sender { stream: write, noise: self.noise.clone(), sent: self.sent },
            Receiver { stream: read, noise: self.noise, received: self.received },
        )
    }
}

fn builder() -> snow::Builder<'static> {
    let pattern = PATTERN.parse().expect("a known pattern");
    snow::Builder::new(pattern).prologue(&HEADER).expect("set once")
}

pub struct Sender<S> {
    stream: WriteHalf<S>,
    noise: Arc<StatelessTransportState>,
    sent: u64,
}

impl<S: AsyncWrite> Sender<S> {
    pub async fn send(&mut self, text: &[u8]) -> Result<()> {
        write_message(&mut self.stream, &self.noise, &mut self.sent, text).await
    }

    pub async fn close(&mut self) {
        let _ = self.stream.shutdown().await;
    }
}

pub struct Receiver<S> {
    stream: ReadHalf<S>,
    noise: Arc<StatelessTransportState>,
    received: u64,
}

impl<S: AsyncRead> Receiver<S> {
    /// Must not be dropped half way and called again: it would begin inside a frame.
    pub async fn receive(&mut self) -> Result<Vec<u8>> {
        read_message(&mut self.stream, &self.noise, &mut self.received).await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[tokio::test]
    async fn both_ends_share_one_hash_and_each_channel_has_its_own() {
        let mut hashes = Vec::new();
        for _ in 0..2 {
            let (a, b) = duplex(4096);
            let (caller, host) = tokio::join!(Channel::call(a), Channel::answer(b));
            let (caller, host) = (caller.unwrap(), host.unwrap());
            assert_eq!(caller.hash(), host.hash());
            assert_eq!(caller.hash().len(), 64);
            hashes.push(caller.hash().to_vec());
        }
        assert_ne!(hashes[0], hashes[1]);
    }

    #[tokio::test]
    async fn text_arrives_whole_in_both_directions_and_is_not_readable_between() {
        let (a, mut middle_a) = duplex(1 << 20);
        let (mut middle_b, b) = duplex(1 << 20);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let tap = seen.clone();
        tokio::spawn(async move {
            let (mut one, mut two) = ([0u8; 4096], [0u8; 4096]);
            loop {
                tokio::select! {
                    n = middle_a.read(&mut one) => { let n = n.unwrap_or(0); if n == 0 { return; } tap.lock().unwrap().extend_from_slice(&one[..n]); middle_b.write_all(&one[..n]).await.unwrap(); }
                    n = middle_b.read(&mut two) => { let n = n.unwrap_or(0); if n == 0 { return; } tap.lock().unwrap().extend_from_slice(&two[..n]); middle_a.write_all(&two[..n]).await.unwrap(); }
                }
            }
        });
        let (caller, host) = tokio::join!(Channel::call(a), Channel::answer(b));
        let ((mut to_host, mut from_host), (mut to_caller, mut from_caller)) = (caller.unwrap().split(), host.unwrap().split());
        let long = "a secret line ".repeat(4000);
        to_host.send(long.as_bytes()).await.unwrap();
        to_caller.send(b"an answer").await.unwrap();
        assert_eq!(from_caller.receive().await.unwrap(), long.as_bytes());
        assert_eq!(from_host.receive().await.unwrap(), b"an answer");
        let seen = seen.lock().unwrap();
        assert!(!seen.windows(8).any(|w| w == b"a secret"));
    }

    #[tokio::test]
    async fn an_older_and_a_newer_app_are_told_apart() {
        for (version, expected) in [(0, Refusal::Older), (2, Refusal::Newer)] {
            let (a, mut b) = duplex(4096);
            b.write_all(&[b'R', b'M', b'V', b'D', version]).await.unwrap();
            assert_eq!(Channel::call(a).await.err(), Some(expected.clone()));
            let (mut a, b) = duplex(4096);
            a.write_all(&[b'R', b'M', b'V', b'D', version]).await.unwrap();
            assert_eq!(Channel::answer(b).await.err(), Some(expected));
            // The host said its own version before it left, so the other side can tell.
            let mut said = Vec::new();
            a.read_to_end(&mut said).await.unwrap();
            assert_eq!(said, [b'R', b'M', b'V', b'D', VERSION]);
        }
    }

    #[tokio::test]
    async fn something_else_at_that_port_is_not_remvanta() {
        let (a, mut b) = duplex(4096);
        b.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await.unwrap();
        assert_eq!(Channel::call(a).await.err(), Some(Refusal::Broken));
    }

    #[tokio::test]
    async fn a_frame_that_is_too_big_cut_off_or_changed_ends_it() {
        let (a, b) = duplex(1 << 20);
        let (caller, host) = tokio::join!(Channel::call(a), Channel::answer(b));
        let (mut caller, mut host) = (caller.unwrap(), host.unwrap());
        assert!(caller.send(&vec![0; 65520]).await.is_err(), "more than one frame holds");
        caller.stream.write_all(&[0, 20, 1, 2, 3]).await.unwrap();
        caller.stream.write_all(&[9; 17]).await.unwrap();
        assert!(host.receive().await.is_err(), "bytes nobody encrypted");
        let (a, b) = duplex(4096);
        let (caller, host) = tokio::join!(Channel::call(a), Channel::answer(b));
        let (mut caller, mut host) = (caller.unwrap(), host.unwrap());
        caller.stream.write_all(&[0, 200, 1, 2, 3]).await.unwrap();
        drop(caller);
        assert!(host.receive().await.is_err(), "a frame that stops half way");
    }

    #[tokio::test]
    async fn a_repeated_frame_is_refused() {
        let (a, mut wire) = duplex(1 << 16);
        let (mut feed, b) = duplex(1 << 16);
        // Carry the handshake by hand, then send the first encrypted frame twice.
        let caller = tokio::spawn(async move {
            let mut c = Channel::call(a).await.unwrap();
            c.send(b"once").await.unwrap();
            c
        });
        let host = tokio::spawn(async move {
            let mut h = Channel::answer(b).await.unwrap();
            (h.receive().await, h.receive().await)
        });
        let mut buffer = [0u8; 4096];
        let n = wire.read(&mut buffer).await.unwrap();
        feed.write_all(&buffer[..n]).await.unwrap();
        let n = feed.read(&mut buffer).await.unwrap();
        wire.write_all(&buffer[..n]).await.unwrap();
        let n = wire.read(&mut buffer).await.unwrap();
        feed.write_all(&buffer[..n]).await.unwrap();
        feed.write_all(&buffer[..n]).await.unwrap();
        let (first, second) = host.await.unwrap();
        assert_eq!(first.unwrap(), b"once");
        assert!(second.is_err());
        drop(caller.await.unwrap());
    }
}
