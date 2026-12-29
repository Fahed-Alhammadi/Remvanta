//! The other end of a tunnel for tests: a server that takes the connection, and a page on it with
//! real keys and frames.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use remvanta_protocol::{
    self as protocol, DeviceKey, Grant, Role,
    tunnel::{Keys, TunnelBinding, TunnelCheck, TunnelKey},
    wire,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::{Request, Response},
        protocol::{CloseFrame, frame::coding::CloseCode},
    },
};
use uuid::Uuid;

const PATIENCE: Duration = Duration::from_secs(10);

/// Waits for something that must come.
pub async fn soon<T>(what: &str, wait: impl Future<Output = T>) -> T {
    tokio::time::timeout(PATIENCE, wait).await.unwrap_or_else(|_| panic!("{what} did not come"))
}

pub struct Server {
    /// `http://127.0.0.1:<port>`
    pub address: String,
    ends: mpsc::UnboundedReceiver<End>,
}

/// One connection that was made to the server.
pub struct End {
    pub path: String,
    pub token: String,
    pub protocol: String,
    ws: WebSocketStream<TcpStream>,
}

impl Server {
    /// `refuse`: the status with which every connection is answered in place of a WebSocket.
    pub async fn start(refuse: Option<u16>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (tell, ends) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                if let Some(status) = refuse {
                    let _ = stream.read(&mut [0; 4096]).await;
                    let answer = format!("HTTP/1.1 {status} Test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = stream.write_all(answer.as_bytes()).await;
                    continue;
                }
                let (mut path, mut token, mut protocol) = Default::default();
                #[allow(clippy::result_large_err)] // the library's own type
                let look = |request: &Request, mut response: Response| {
                    let header = |name| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
                    (path, token, protocol) = (request.uri().to_string(), header("authorization"), header("sec-websocket-protocol"));
                    response.headers_mut().insert("sec-websocket-protocol", "remvanta.tunnel.v1".parse().unwrap());
                    Ok(response)
                };
                let Ok(ws) = tokio_tungstenite::accept_hdr_async(stream, look).await else { continue };
                if tell.send(End { path, token, protocol, ws }).is_err() {
                    return;
                }
            }
        });
        Server { address, ends }
    }

    pub async fn end(&mut self) -> End {
        soon("a connection to the server", self.ends.recv()).await.unwrap()
    }

    /// Whether somebody connects within this time.
    pub async fn dialled(&mut self, within: Duration) -> bool {
        tokio::time::timeout(within, self.ends.recv()).await.is_ok()
    }
}

impl End {
    pub async fn send_raw(&mut self, message: Message) {
        self.ws.send(message).await.unwrap();
    }

    /// The same when the other side may have gone already.
    pub async fn try_raw(&mut self, message: Message) {
        let _ = self.ws.send(message).await;
    }

    /// The next message, or None when the other side has gone.
    pub async fn raw(&mut self) -> Option<Vec<u8>> {
        loop {
            match soon("a message", self.ws.next()).await {
                Some(Ok(Message::Binary(data))) => return Some(data.to_vec()),
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                _ => return None,
            }
        }
    }

    pub async fn quiet(&mut self, how_long: Duration) -> bool {
        tokio::time::timeout(how_long, self.ws.next()).await.is_err()
    }

    pub async fn close(mut self, code: u16) {
        let _ = self.ws.close(Some(CloseFrame { code: CloseCode::from(code), reason: "".into() })).await;
    }
}

/// The page's side of one tunnel.
pub struct Line {
    pub end: End,
    pub keys: Keys,
}

impl Line {
    pub async fn frame(&mut self, kind: u8, content: &[u8]) {
        let frame = self.keys.send.seal(kind, content).unwrap();
        self.end.send_raw(Message::binary(frame)).await;
    }

    pub async fn control(&mut self, message: &str) {
        self.frame(1, message.as_bytes()).await;
    }

    /// A clipboard or files message, in pieces.
    pub async fn message(&mut self, kind: u8, message: &[u8]) {
        if message.is_empty() {
            return self.frame(kind, &[1]).await;
        }
        let mut pieces = message.chunks(protocol::tunnel::MAX_CONTENT - 1).peekable();
        while let Some(piece) = pieces.next() {
            let last = u8::from(pieces.peek().is_none());
            self.frame(kind, &[&[last], piece].concat()).await;
        }
    }

    /// The next frame. None when the tunnel is over.
    pub async fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        let frame = self.end.raw().await?;
        Some(self.keys.receive.open(&frame).expect("a frame in its turn"))
    }

    /// The next whole message of this kind; what else comes is passed over.
    pub async fn hears(&mut self, kind: u8) -> Vec<u8> {
        let mut whole = Vec::new();
        loop {
            let (came, data) = self.next().await.expect("the tunnel is open");
            if came != kind {
                continue;
            }
            if kind == 1 {
                return data;
            }
            whole.extend_from_slice(&data[1..]);
            if data[0] == 1 {
                return whole;
            }
        }
    }

    /// The next whole picture: its number, whether it can stand alone, and the data.
    pub async fn picture(&mut self) -> (u32, bool, Vec<u8>) {
        let mut whole = Vec::new();
        loop {
            let (kind, data) = self.next().await.expect("the tunnel is open");
            if kind != 5 {
                continue;
            }
            whole.extend_from_slice(&data[5..]);
            if data[0] & 1 == 1 {
                return (u32::from_be_bytes(data[1..5].try_into().unwrap()), data[0] & 2 == 2, whole);
            }
        }
    }
}

/// A page with a device key of its own.
pub struct Page {
    pub device: Uuid,
    pub key: DeviceKey,
    pub nonce: [u8; 32],
}

impl Page {
    pub fn new() -> Page {
        Page { device: Uuid::from_u128(2), key: DeviceKey::generate().unwrap(), nonce: [3; 32] }
    }

    /// Checks an offer as the page does, and answers it.
    pub fn answer(&self, offer: &wire::TunnelDescription, grant: &Grant, host_key: &[u8], last_n: u32) -> (wire::TunnelDescription, Keys) {
        let own = TunnelKey::generate().unwrap();
        let public = *own.public_key();
        let host_nonce = protocol::decode(&offer.binding.nonce).unwrap().try_into().unwrap();
        let message = TunnelBinding {
            role: Role::Answer,
            grant,
            signer_device_id: self.device,
            peer_device_id: grant.host_device_id,
            n: offer.n,
            signer_key: &public,
            peer_key: &protocol::decode(&offer.key).unwrap(),
            signer_nonce: self.nonce,
            peer_nonce: host_nonce,
        }
        .message();
        let check = TunnelCheck {
            grant,
            role: Role::Offer,
            own_device_id: self.device,
            peer_device_id: grant.host_device_id,
            peer_public_key: host_key,
            own_nonce: self.nonce,
            peer_nonce: host_nonce,
            now: crate::grant::now_unix(),
            last_n,
        };
        let keys = check.keys(offer, own).expect("an honest offer");
        let signature = self.key.sign(&message);
        let binding = wire::Binding { v: 1, device_id: self.device, nonce: protocol::encode(&self.nonce), signature };
        (wire::TunnelDescription { n: offer.n, key: protocol::encode(&public), binding }, keys)
    }
}
