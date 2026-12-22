//! Direct connections on real sockets: the listener of the far computer, the call of the near
//! one, and the two-way traffic of a session.

use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use remvanta_protocol::wire;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use uuid::Uuid;

use super::{
    address,
    book::{Book, Replaced, Saved},
    channel::Channel,
    limits::{Limits, Places},
    password::PasswordFile,
    prove::{Desk, End, Message, Proven, Refusal, Wanted, prove_caller, prove_host, turn_away, welcome},
};
use crate::{grant::now_unix, store::Store};

const LIMITS: &str = "limits.json";
const PASSWORD: &str = "password.json";
/// How long a caller has to prove who it is.
const PROOF_TIME: Duration = Duration::from_secs(10);
/// How long one address is tried.
const CALL_TIME: Duration = Duration::from_secs(5);

/// What the listener and the engine both look at: the stored lists, the password's record
/// and the count of wrong attempts.
pub struct Door {
    pub end: End,
    pub store: Store,
    pub book: Mutex<Book>,
    password: Mutex<Option<PasswordFile>>,
    limits: Mutex<Limits>,
    places: Places,
}

impl Door {
    pub fn open(store: Store, end: End, book: Book) -> Door {
        let read = |name: &str| store.read(name);
        let password = read(PASSWORD).and_then(|b| serde_json::from_slice(&b).ok());
        let limits = read(LIMITS).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Door { end, book: Mutex::new(book), password: Mutex::new(password), limits: Mutex::new(limits), places: Places::default(), store }
    }

    pub fn has_password(&self) -> bool {
        self.password.lock().expect("password").is_some()
    }

    pub fn set_password(&self, file: PasswordFile) -> anyhow::Result<()> {
        self.store.write(PASSWORD, &serde_json::to_vec(&file)?)?;
        *self.password.lock().expect("password") = Some(file);
        Ok(())
    }

    /// Changes the lists and writes them. What could not be written is not kept either.
    pub fn change(&self, how: impl FnOnce(&mut Book)) -> anyhow::Result<()> {
        let mut book = self.book.lock().expect("book");
        let mut next = book.clone();
        how(&mut next);
        next.save(&self.store)?;
        *book = next;
        Ok(())
    }

    fn known_address(&self, from: IpAddr) -> bool {
        let from = from.to_string();
        self.book.lock().expect("book").callers.iter().any(|c| c.address == from)
    }

    fn count(&self, how: impl FnOnce(&mut Limits)) {
        let mut limits = self.limits.lock().expect("limits");
        how(&mut limits);
        if let Err(error) = serde_json::to_vec(&*limits).map_err(Into::into).and_then(|b| self.store.write(LIMITS, &b)) {
            log!("direct: the count of wrong passwords could not be written: {error}");
        }
    }
}

impl Desk for Door {
    fn end(&self) -> &End {
        &self.end
    }
    fn replaced(&self) -> Option<Replaced> {
        self.book.lock().expect("book").replaced.clone()
    }
    fn password(&self) -> Option<PasswordFile> {
        self.password.lock().expect("password").clone()
    }
    fn key_of(&self, caller: Uuid) -> Option<String> {
        self.book.lock().expect("book").callers.iter().find(|c| c.device_id == caller).map(|c| c.public_key.clone())
    }
    fn may_try(&self, from: IpAddr) -> Result<(), u64> {
        self.limits.lock().expect("limits").may_try(from, now_unix())
    }
    fn began(&self, from: IpAddr) {
        self.count(|limits| limits.began(from, now_unix()));
    }
    fn right(&self, from: IpAddr) {
        self.count(|limits| limits.right(from));
    }
}

/// News for the engine.
pub enum News {
    /// Someone proved who they are and waits to be let in.
    Caller {
        channel: Box<Channel<TcpStream>>,
        proven: Box<Proven>,
        from: IpAddr,
    },
    /// A wrong password was tried from here.
    Wrong {
        from: IpAddr,
    },
    /// The computer that was called let this one in.
    Connected {
        channel: Box<Channel<TcpStream>>,
        proven: Box<Proven>,
        address: String,
    },
    Failed {
        address: String,
        device_id: Option<Uuid>,
        refusal: Refusal,
    },
    /// The other end of a session said something.
    Said(Uuid, wire::Envelope),
    /// The channel of a session is gone.
    Gone(Uuid),
}

pub type Tell = Arc<dyn Fn(News) + Send + Sync>;

/// Opens the port for IPv4, and for IPv6 where the computer has it.
pub fn bind(port: u16) -> io::Result<Vec<std::net::TcpListener>> {
    let open = |address: SocketAddr| -> io::Result<std::net::TcpListener> {
        let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
        if address.is_ipv6() {
            socket.set_only_v6(true)?;
        }
        // Elsewhere this only means: not held up by connections that just ended. On Windows it
        // would let two programs have the port.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&address.into())?;
        socket.listen(16)?;
        Ok(socket.into())
    };
    let four = open(([0, 0, 0, 0], port).into())?;
    let port = four.local_addr()?.port();
    match open(([0u16; 8], port).into()) {
        Ok(six) => Ok(vec![four, six]),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => Err(error),
        Err(_) => Ok(vec![four]),
    }
}

/// Waits for callers until it is stopped.
pub async fn listen(listener: std::net::TcpListener, door: Arc<Door>, tell: Tell) {
    let Ok(listener) = TcpListener::from_std(listener) else { return };
    loop {
        let Ok((stream, from)) = listener.accept().await else {
            // Out of file handles, for one: give it a moment.
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        let from = address::plain(from.ip());
        let own = address::own_network(from, false)
            || address::own_network(from, stream.local_addr().is_ok_and(|local| address::is_vpn_address(local.ip())));
        // Closed without a word: who is not on the own network does not learn what is here.
        let Some(place) = own.then(|| door.places.take(from, door.known_address(from))).flatten() else { continue };
        let _ = stream.set_nodelay(true);
        let (door, tell) = (door.clone(), tell.clone());
        tokio::spawn(async move {
            let _place = place;
            let proof = async {
                let mut channel = Channel::answer(stream).await?;
                let proven = prove_host(&mut channel, &*door, from).await?;
                Ok::<_, Refusal>((channel, proven))
            };
            match tokio::time::timeout(PROOF_TIME, proof).await {
                Ok(Ok((channel, proven))) => tell(News::Caller { channel: Box::new(channel), proven: Box::new(proven), from }),
                Ok(Err(Refusal::WrongPassword)) => tell(News::Wrong { from }),
                Ok(Err(refusal)) => log!("direct: a caller from {from} was not let in: {}", refusal.code()),
                Err(_) => log!("direct: a caller from {from} did not say who it is in time"),
            }
        });
    }
}

/// The addresses of the own network that a typed address stands for.
pub async fn find(typed: &str) -> Result<Vec<SocketAddr>, Refusal> {
    let (host, port) = address::parse(typed).ok_or(Refusal::BadAddress)?;
    let found: Vec<IpAddr> = match host.parse() {
        Ok(ip) => vec![ip],
        Err(_) => {
            let looked = tokio::time::timeout(CALL_TIME, tokio::net::lookup_host((host.as_str(), port))).await;
            looked.map_err(|_| Refusal::NoAnswer)?.map_err(|_| Refusal::NoAnswer)?.map(|a| a.ip()).collect()
        }
    };
    if found.is_empty() {
        return Err(Refusal::NoAnswer);
    }
    let usable = address::usable(&found, address::reached_over_vpn);
    if usable.is_empty() { Err(Refusal::NotOwnNetwork) } else { Ok(usable.into_iter().map(|ip| (ip, port).into()).collect()) }
}

/// Whom to call, and with what.
pub enum Call {
    Known(Saved),
    Password { address: String, password: super::Secret },
}

/// Calls the other computer and proves who this one is.
pub async fn call(me: End, call: Call, capabilities: Vec<String>) -> Result<(Channel<TcpStream>, Proven), Refusal> {
    let typed = match &call {
        Call::Known(saved) => &saved.address,
        Call::Password { address, .. } => address,
    };
    let mut stream = None;
    for address in find(typed).await? {
        if let Ok(Ok(open)) = tokio::time::timeout(CALL_TIME, TcpStream::connect(address)).await {
            stream = Some(open);
            break;
        }
    }
    let stream = stream.ok_or(Refusal::NoAnswer)?;
    let _ = stream.set_nodelay(true);
    let proof = async {
        let mut channel = Channel::call(stream).await?;
        let wanted = match &call {
            Call::Known(saved) => Wanted::Known(saved),
            Call::Password { password, .. } => Wanted::Password(&password.0),
        };
        let proven = prove_caller(&mut channel, &me, wanted, &capabilities).await?;
        Ok((channel, proven))
    };
    tokio::time::timeout(PROOF_TIME * 2, proof).await.map_err(|_| Refusal::NoAnswer)?
}

/// Tells a proven caller that this computer is taken.
pub async fn busy(mut channel: Channel<TcpStream>) {
    let _ = tokio::time::timeout(CALL_TIME, turn_away(&mut channel)).await;
}

/// Carries a session's messages both ways until either side ends it. `greet`: this side
/// was called, and first lets the caller in.
pub async fn carry(
    mut channel: Channel<TcpStream>,
    id: Uuid,
    greet: Option<(End, Proven)>,
    mut outgoing: mpsc::UnboundedReceiver<wire::Envelope>,
    tell: Tell,
) {
    if let Some((end, proven)) = greet
        && !matches!(tokio::time::timeout(CALL_TIME, welcome(&mut channel, &end, &proven, proven.expires_at)).await, Ok(Ok(())))
    {
        return tell(News::Gone(id));
    }
    let (mut sender, mut receiver) = channel.split();
    let heard = tell.clone();
    let reading = tokio::spawn(async move {
        while let Ok(text) = receiver.receive().await {
            match serde_json::from_slice(&text) {
                Ok(Message::Signal { envelope }) => heard(News::Said(id, envelope)),
                // Nothing else belongs here any more.
                _ => break,
            }
        }
        heard(News::Gone(id));
    });
    // Ends when the engine drops the session, after its last words were sent.
    while let Some(envelope) = outgoing.recv().await {
        let Ok(text) = serde_json::to_vec(&Message::Signal { envelope }) else { continue };
        if !matches!(tokio::time::timeout(CALL_TIME, sender.send(&text)).await, Ok(Ok(()))) {
            break;
        }
    }
    sender.close().await;
    // A moment for the other side to read them before the connection is dropped.
    tokio::time::sleep(Duration::from_millis(500)).await;
    reading.abort();
    tell(News::Gone(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_taken_port_is_said() {
        let first = bind(0).unwrap();
        let port = first[0].local_addr().unwrap().port();
        assert!(bind(port).is_err());
        drop(first);
        assert!(bind(port).is_ok(), "free again at once");
    }

    #[tokio::test]
    async fn an_address_on_the_internet_is_never_called() {
        assert_eq!(find("8.8.8.8").await, Err(Refusal::NotOwnNetwork));
        assert_eq!(find("192.168.1.20:5000").await, Ok(vec!["192.168.1.20:5000".parse().unwrap()]));
        assert_eq!(find("not an address").await, Err(Refusal::BadAddress));
        assert_eq!(find("no-such-computer.invalid").await, Err(Refusal::NoAnswer));
    }
}
