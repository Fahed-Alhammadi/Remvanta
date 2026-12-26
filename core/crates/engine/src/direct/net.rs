//! Direct connections on real sockets: the listener of the far computer, the call of the near
//! one, and the two-way traffic of a session.

use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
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
    book::{Book, PASSWORD, Replaced, Saved},
    channel::Channel,
    limits::{Limits, Places},
    password::PasswordFile,
    prove::{Desk, End, Message, OnServer, Proven, Refusal, Wanted, prove_caller, prove_host, turn_away, welcome},
};
use crate::{grant::now_unix, store::Store};

const LIMITS: &str = "limits.json";
/// How long a caller has to prove who it is.
const PROOF_TIME: Duration = Duration::from_secs(10);
/// More messages about one session in a second than any computer has reason to send.
const MOST_A_SECOND: u32 = 300;
/// How long one address is tried.
const CALL_TIME: Duration = Duration::from_secs(5);

/// What the listener and the engine both look at: the stored lists, the password's record
/// and the count of wrong attempts.
pub struct Door {
    pub end: End,
    pub store: Store,
    pub book: Mutex<Book>,
    /// The password's record, and how often it was changed since the start: a login begun with
    /// an earlier one is worth nothing.
    password: Mutex<(u64, Option<PasswordFile>)>,
    /// The lists hold something that could not be written.
    unsaved: AtomicBool,
    /// Callers that were turned away, for the log: when it was last said, and how often not.
    quiet: Mutex<HashMap<IpAddr, (Instant, u32)>>,
    limits: Mutex<Limits>,
    places: Places,
}

impl Door {
    pub fn open(store: Store, end: End, book: Book) -> Door {
        let read = |name: &str| store.read(name);
        let password = read(PASSWORD).and_then(|b| serde_json::from_slice(&b).ok());
        let limits = read(LIMITS).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Door {
            end,
            book: Mutex::new(book),
            password: Mutex::new((0, password)),
            unsaved: AtomicBool::new(false),
            quiet: Mutex::default(),
            limits: Mutex::new(limits),
            places: Places::default(),
            store,
        }
    }

    pub fn has_password(&self) -> bool {
        self.password.lock().expect("password").1.is_some()
    }

    pub fn set_password(&self, file: PasswordFile) -> anyhow::Result<()> {
        self.store.write(PASSWORD, &serde_json::to_vec(&file)?)?;
        let mut password = self.password.lock().expect("password");
        *password = (password.0 + 1, Some(file));
        Ok(())
    }

    /// Whether a caller that proved itself is still welcome. The password or the list may have
    /// changed while it did.
    pub fn lets_in(&self, proven: &Proven) -> bool {
        if proven.by_password {
            return self.password.lock().expect("password").0 == proven.round;
        }
        self.key_of(proven.peer.device_id).as_ref() == Some(&proven.peer.public_key)
    }

    /// Remembers a computer this one was let in by. `found`: nobody typed this address, the network named it.
    pub fn keep(&self, proven: &Proven, address: &str, found: bool) -> Result<(), Refusal> {
        let peer = &proven.peer;
        let known = self.book.lock().expect("book").saved.iter().find(|s| s.device_id == peer.device_id).cloned();
        // Every computer tells its id to whoever calls, so another one can say the same. Its
        // password proves that it is the one that was called now, not the one from before.
        if proven.by_password && known.as_ref().is_some_and(|saved| saved.public_key != peer.public_key) {
            return Err(Refusal::Changed);
        }
        let kept = self.change(|book| match book.saved.iter_mut().find(|s| s.device_id == peer.device_id) {
            Some(saved) => {
                saved.system = proven.system.clone();
                // Also when it says nothing: it is on no server any more.
                saved.on_server = proven.on_server.clone();
                if !proven.by_password {
                    saved.public_key = peer.public_key.clone();
                }
                // What a person gave the password for is taken; when it was found as well, only if it is the
                // computer's own. Without the password it takes the place of a number in this network only, and
                // the computer has to say that it has it: a proof can be passed on from somewhere else.
                let its_own = || address::parse(address).and_then(|(host, _)| host.parse().ok()) == proven.at && proven.at.is_some();
                if (proven.by_password && (!found || its_own())) || (address::neighbour(&saved.address) && its_own()) {
                    saved.address = address.to_owned();
                }
            }
            None if proven.by_password => book.saved.push(Saved {
                device_id: peer.device_id,
                public_key: peer.public_key.clone(),
                name: peer.name.clone(),
                platform: peer.platform.clone(),
                address: address.to_owned(),
                system: proven.system.clone(),
                on_server: proven.on_server.clone(),
            }),
            // Removed from the list while it was being called.
            None => {}
        });
        if let Err(error) = kept {
            log!("direct: the computer could not be saved: {error:#}");
        }
        Ok(())
    }

    /// A change that takes access away holds at once, also when it cannot be written now.
    pub fn take_away(&self, how: impl FnOnce(&mut Book)) -> anyhow::Result<()> {
        let mut book = self.book.lock().expect("book");
        how(&mut book);
        let written = book.save(&self.store);
        self.unsaved.store(written.is_err(), Relaxed);
        written
    }

    pub fn unsaved(&self) -> bool {
        self.unsaved.load(Relaxed)
    }

    /// Tries again to write what could not be written.
    pub fn save_again(&self) {
        if self.unsaved() && self.book.lock().expect("book").save(&self.store).is_ok() {
            self.unsaved.store(false, Relaxed);
        }
    }

    /// Says in the log that a caller was turned away, at most once a minute for each address:
    /// nobody can push older lines out of the log by knocking.
    fn turned_away(&self, from: IpAddr, why: &str) {
        let mut quiet = self.quiet.lock().expect("quiet");
        if quiet.len() >= 256 {
            quiet.retain(|_, (said, _)| said.elapsed() < Duration::from_secs(60));
            if quiet.len() >= 256 {
                return;
            }
        }
        match quiet.get_mut(&from) {
            Some((said, more)) if said.elapsed() < Duration::from_secs(60) => *more += 1,
            earlier => {
                let more = earlier.map_or(0, |(_, more)| *more);
                quiet.insert(from, (Instant::now(), 0));
                log!(
                    "direct: a caller from {from} was not let in: {why}{}",
                    if more > 0 { format!(" (and {more} more)") } else { String::new() }
                );
            }
        }
    }

    /// Changes the lists and writes them. What could not be written is not kept either.
    pub fn change(&self, how: impl FnOnce(&mut Book)) -> anyhow::Result<()> {
        let mut book = self.book.lock().expect("book");
        let mut next = book.clone();
        how(&mut next);
        next.save(&self.store)?;
        self.unsaved.store(false, Relaxed);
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
    fn password(&self) -> Option<(u64, PasswordFile)> {
        let password = self.password.lock().expect("password");
        password.1.clone().map(|file| (password.0, file))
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

/// The door as one caller sees it: it also knows whether this caller tried a password.
struct Visit {
    door: Arc<Door>,
    tried: AtomicBool,
}

impl Desk for Visit {
    fn end(&self) -> &End {
        self.door.end()
    }
    fn replaced(&self) -> Option<Replaced> {
        self.door.replaced()
    }
    fn password(&self) -> Option<(u64, PasswordFile)> {
        self.door.password()
    }
    fn key_of(&self, caller: Uuid) -> Option<String> {
        self.door.key_of(caller)
    }
    fn may_try(&self, from: IpAddr) -> Result<(), u64> {
        self.door.may_try(from)
    }
    fn began(&self, from: IpAddr) {
        self.tried.store(true, Relaxed);
        self.door.began(from);
    }
    fn right(&self, from: IpAddr) {
        self.tried.store(false, Relaxed);
        self.door.right(from);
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
    /// A caller was turned away: `wrong_password`, `too_many` or `not_known`.
    Refused {
        from: IpAddr,
        code: &'static str,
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

/// Opens the port for IPv4, and for IPv6 where the computer has it. `only_here`: no other
/// computer can reach it (a version that is being tried).
pub fn bind(port: u16, only_here: bool) -> io::Result<Vec<std::net::TcpListener>> {
    let open = |address: SocketAddr| -> io::Result<std::net::TcpListener> {
        let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
        if address.is_ipv6() {
            socket.set_only_v6(true)?;
        }
        // Elsewhere this only means: not held up by connections that just ended. On Windows it
        // would let two programs have the port.
        #[cfg(unix)]
        socket.set_reuse_address(true)?;
        #[cfg(windows)]
        alone(&socket)?;
        socket.set_nonblocking(true)?;
        socket.bind(&address.into())?;
        socket.listen(16)?;
        Ok(socket.into())
    };
    if only_here {
        return Ok(vec![open(([127, 0, 0, 1], port).into())?]);
    }
    let four = open(([0, 0, 0, 0], port).into())?;
    let port = four.local_addr()?.port();
    match open(([0u16; 8], port).into()) {
        Ok(six) => Ok(vec![four, six]),
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => Err(error),
        Err(_) => Ok(vec![four]),
    }
}

/// Without this, another program on a Windows computer could take the port over.
#[cfg(windows)]
fn alone(socket: &Socket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{SO_EXCLUSIVEADDRUSE, SOL_SOCKET, setsockopt};
    let on = 1i32;
    // SAFETY: the socket is open, and the value is an i32 that lives through the call.
    let result = unsafe { setsockopt(socket.as_raw_socket() as _, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&raw const on).cast(), 4) };
    if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Waits for callers until it is stopped. Who is still proving itself then is stopped too.
pub async fn listen(listener: std::net::TcpListener, door: Arc<Door>, tell: Tell) {
    let Ok(listener) = TcpListener::from_std(listener) else { return };
    let mut proofs = tokio::task::JoinSet::new();
    loop {
        // Those that are done are let go of, so that the set does not grow.
        while proofs.try_join_next().is_some() {}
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
        proofs.spawn(async move {
            let _place = place;
            let visit = Visit { door, tried: AtomicBool::new(false) };
            let proof = async {
                let mut channel = Channel::answer(stream).await?;
                let proven = prove_host(&mut channel, &visit, from).await?;
                Ok::<_, Refusal>((channel, proven))
            };
            match tokio::time::timeout(PROOF_TIME, proof).await {
                Ok(Ok((channel, proven))) => tell(News::Caller { channel: Box::new(channel), proven: Box::new(proven), from }),
                // However it ended: a password was tried, and it did not prove right.
                _ if visit.tried.load(Relaxed) => tell(News::Refused { from, code: "wrong_password" }),
                Ok(Err(refusal @ (Refusal::TooMany(_) | Refusal::NotKnown))) => tell(News::Refused { from, code: refusal.code() }),
                Ok(Err(refusal)) => visit.door.turned_away(from, refusal.code()),
                Err(_) => visit.door.turned_away(from, "it did not say who it is in time"),
            }
        });
    }
}

/// The addresses of the own network that a typed address stands for.
pub async fn find(typed: &str) -> Result<Vec<SocketAddr>, Refusal> {
    let (host, port) = address::parse(typed).ok_or(Refusal::BadAddress)?;
    // A link-local address of a name comes with the interface it is on: kept as it is.
    let found: Vec<SocketAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![(ip, port).into()],
        Err(_) => {
            let looked = tokio::time::timeout(CALL_TIME, tokio::net::lookup_host((host.as_str(), port))).await;
            looked.map_err(|_| Refusal::NoAnswer)?.map_err(|_| Refusal::NoAnswer)?.collect()
        }
    };
    if found.is_empty() {
        return Err(Refusal::NoAnswer);
    }
    let ips: Vec<IpAddr> = found.iter().map(SocketAddr::ip).collect();
    let usable = address::usable(&ips, address::reached_over_vpn);
    let found: Vec<SocketAddr> = found.into_iter().filter(|a| usable.contains(&a.ip())).collect();
    if found.is_empty() { Err(Refusal::NotOwnNetwork) } else { Ok(found) }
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

/// What the far computer tells a caller it lets in.
pub struct Greeting {
    pub end: End,
    pub proven: Proven,
    pub on_server: Option<OnServer>,
}

/// Carries a session's messages both ways until either side ends it. `greet`: this side
/// was called, and first lets the caller in.
pub async fn carry(
    mut channel: Channel<TcpStream>,
    id: Uuid,
    greet: Option<Greeting>,
    mut outgoing: mpsc::UnboundedReceiver<wire::Envelope>,
    tell: Tell,
) {
    if let Some(Greeting { end, proven, on_server }) = greet {
        let at = channel.stream.local_addr().ok().map(|local| address::plain(local.ip()));
        let said = welcome(&mut channel, &end, &proven, proven.expires_at, on_server, at);
        if !matches!(tokio::time::timeout(CALL_TIME, said).await, Ok(Ok(()))) {
            return tell(News::Gone(id));
        }
    }
    let (mut sender, mut receiver) = channel.split();
    let heard = tell.clone();
    let reading = tokio::spawn(async move {
        let (mut since, mut count) = (Instant::now(), 0);
        while let Ok(text) = receiver.receive().await {
            if since.elapsed() > Duration::from_secs(1) {
                (since, count) = (Instant::now(), 0);
            }
            count += 1;
            if count > MOST_A_SECOND {
                log!("session {id}: the other computer sends too much; it is not listened to any more");
                break;
            }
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

    #[test]
    fn a_trial_listens_on_this_computer_only() {
        let sockets = bind(0, true).unwrap();
        assert_eq!(sockets.len(), 1);
        assert!(sockets.iter().all(|socket| socket.local_addr().unwrap().ip().is_loopback()));
    }

    #[tokio::test]
    async fn a_taken_port_is_said() {
        let first = bind(0, false).unwrap();
        let port = first[0].local_addr().unwrap().port();
        assert!(bind(port, false).is_err());
        drop(first);
        assert!(bind(port, false).is_ok(), "free again at once");
    }

    use remvanta_protocol::{DeviceKey, direct, encode};

    use crate::{
        devkey::Key,
        direct::password::{CallerLogin, make},
    };

    const OLD: &str = "correct horse battery";

    fn end() -> End {
        let key = Arc::new(Key::Software(DeviceKey::generate().unwrap()));
        End { device_id: Uuid::new_v4(), key, name: "PC".into(), system: String::new(), platform: "linux".into() }
    }

    /// A far computer on a port of its own, and the news it gives.
    fn far() -> (Arc<Door>, u16, mpsc::UnboundedReceiver<News>, tokio::task::JoinHandle<()>) {
        let dir = std::env::temp_dir().join(format!("remvanta-door-{}", Uuid::new_v4()));
        let store = Store::open(&dir).unwrap();
        let book = Book::open(&store).unwrap();
        let door = Arc::new(Door::open(store, End { device_id: book.device_id, ..end() }, book));
        door.set_password(make(OLD).unwrap()).unwrap();
        let (news, heard) = mpsc::unbounded_channel();
        let socket = bind(0, false).unwrap().remove(0);
        let port = socket.local_addr().unwrap().port();
        let listening = tokio::spawn(listen(socket, door.clone(), Arc::new(move |n| drop(news.send(n)))));
        (door, port, heard, listening)
    }

    #[tokio::test]
    async fn what_a_computer_says_of_its_server_is_kept_and_forgotten() {
        let (door, ..) = far();
        let id = Uuid::new_v4();
        let said = super::super::book::ServerProof { device_id: Uuid::new_v4(), hash: "aa".into(), signature: "bb".into() };
        let on_server = || door.book.lock().unwrap().saved[0].on_server.clone();
        door.keep(&Proven { on_server: Some(said.clone()), ..proven(id, "key", true) }, "192.168.1.20", false).unwrap();
        assert_eq!(on_server(), Some(said));
        door.keep(&proven(id, "key", false), "192.168.1.20", false).unwrap();
        assert_eq!(on_server(), None, "it left its server");
    }

    async fn knock(port: u16) -> Channel<TcpStream> {
        let mut channel = Channel::call(TcpStream::connect(("127.0.0.1", port)).await.unwrap()).await.unwrap();
        assert!(matches!(channel.message().await, Ok(Message::HostProof { .. })));
        channel
    }

    /// Goes through a login up to the far computer's answer.
    async fn half_a_login(channel: &mut Channel<TcpStream>, word: &str) -> (CallerLogin, Vec<u8>) {
        let (login, first) = CallerLogin::start(word).unwrap();
        channel.say(&Message::Login1 { data: encode(&first) }).await.unwrap();
        let Ok(Message::Login2 { data }) = channel.message().await else { panic!("no answer") };
        (login, remvanta_protocol::decode(&data).unwrap())
    }

    #[tokio::test]
    async fn a_login_begun_with_the_old_password_does_not_outlive_a_change() {
        let (door, port, mut heard, _listening) = far();
        let mut channel = knock(port).await;
        let (login, second) = half_a_login(&mut channel, OLD).await;
        door.set_password(make("another long password").unwrap()).unwrap();
        let hash = channel.hash().to_vec();
        let last = login.finish(OLD, &second, &hash).unwrap();
        let _ = channel.say(&Message::Login3 { data: encode(&last) }).await;
        let me = end();
        let signature = me.key.sign(&direct::caller_message(&hash, me.device_id, door.end.device_id)).unwrap();
        let proof = Message::CallerProof {
            device_id: me.device_id,
            public_key: encode(&me.key.public_key()),
            signature,
            name: "Laptop".into(),
            platform: "linux".into(),
            key_protection: "software".into(),
            capabilities: vec!["view".into()],
        };
        let _ = channel.say(&proof).await;
        if let Some(News::Caller { proven, .. }) = heard.recv().await {
            assert!(!door.lets_in(&proven), "the old password still opened the door");
        }
    }

    #[tokio::test]
    async fn closing_the_port_also_ends_a_proof_that_is_under_way() {
        let (_door, port, _heard, listening) = far();
        let mut channel = knock(port).await;
        half_a_login(&mut channel, OLD).await;
        listening.abort();
        let _ = listening.await;
        assert!(channel.message().await.is_err(), "the caller is still being listened to");
    }

    #[tokio::test]
    async fn a_guess_is_told_however_it_ends() {
        let (_door, port, mut heard, _listening) = far();
        for how in 0..3 {
            let mut channel = knock(port).await;
            half_a_login(&mut channel, "wrong horse battery").await;
            match how {
                0 => drop(channel),
                1 => channel.say(&Message::Login3 { data: "%%%".into() }).await.unwrap(),
                _ => channel.send(b"no message at all").await.unwrap(),
            }
            assert!(matches!(heard.recv().await, Some(News::Refused { code: "wrong_password", .. })), "{how}");
        }
    }

    fn proven(device_id: Uuid, key: &str, by_password: bool) -> Proven {
        let peer = wire::Peer {
            device_id,
            name: "Office PC".into(),
            public_key: key.into(),
            key_fingerprint: String::new(),
            verification_code: String::new(),
            key_protection: String::new(),
            platform: "linux".into(),
        };
        Proven {
            peer,
            capabilities: vec!["view".into()],
            system: String::new(),
            session_id: Uuid::new_v4(),
            expires_at: 0,
            by_password,
            round: 0,
            on_server: None,
            at: None,
        }
    }

    #[tokio::test]
    async fn another_computer_cannot_take_a_saved_ones_place() {
        let (door, ..) = far();
        let id = Uuid::new_v4();
        assert_eq!(door.keep(&proven(id, "key of the office", true), "192.168.1.20", false), Ok(()));
        // It says it is the same computer, and only its own password was typed.
        assert_eq!(door.keep(&proven(id, "key of a stranger", true), "192.168.1.66", false), Err(Refusal::Changed));
        let saved = door.book.lock().unwrap().saved.clone();
        assert_eq!((saved.len(), saved[0].public_key.as_str(), saved[0].address.as_str()), (1, "key of the office", "192.168.1.20"));
        // The same computer at a new address, by password: found again.
        assert_eq!(door.keep(&proven(id, "key of the office", true), "192.168.1.30", false), Ok(()));
        assert_eq!(door.book.lock().unwrap().saved[0].address, "192.168.1.30");
        // Opened as a known computer, its key may have been replaced; that was proved before.
        assert_eq!(door.keep(&proven(id, "its next key", false), "192.168.1.30", false), Ok(()));
        assert_eq!(door.book.lock().unwrap().saved[0].public_key, "its next key");
        // Removed from the list while it was being called: it stays removed.
        door.change(|book| book.saved.clear()).unwrap();
        assert_eq!(door.keep(&proven(id, "its next key", false), "192.168.1.30", false), Ok(()));
        assert!(door.book.lock().unwrap().saved.is_empty());
    }

    #[tokio::test]
    async fn an_address_that_was_found_is_kept_only_when_it_is_the_computers_own() {
        // Needs a network of this computer to be in; without one there is nothing to show.
        let Some(here) = address::here().into_iter().find(|ip| ip.is_ipv4() && address::neighbour(&ip.to_string())) else { return };
        let (door, ..) = far();
        let (id, here) = (Uuid::new_v4(), here.to_string());
        let address = || door.book.lock().unwrap().saved[0].address.clone();
        let at = |ip: &str, by_password| Proven { at: Some(ip.parse().unwrap()), ..proven(id, "key", by_password) };
        door.keep(&proven(id, "key", true), &here, false).unwrap();
        door.keep(&at("192.168.250.1", false), "192.168.250.66", true).unwrap();
        assert_eq!(address(), here, "somebody passed the call on");
        door.keep(&proven(id, "key", false), "192.168.250.66", true).unwrap();
        assert_eq!(address(), here, "it did not say where it is");
        door.keep(&at("192.168.250.1", false), "192.168.250.1:5000", true).unwrap();
        assert_eq!(address(), "192.168.250.1:5000");
        // A name and a VPN's address stay, until the person gives the password for another one.
        for stays in ["office-pc.local", "100.80.1.4"] {
            door.keep(&proven(id, "key", true), stays, false).unwrap();
            door.keep(&at("192.168.250.1", false), "192.168.250.1", true).unwrap();
            door.keep(&proven(id, "key", true), "192.168.250.1", true).unwrap();
            assert_eq!(address(), stays);
            door.keep(&at("192.168.250.1", true), "192.168.250.1", true).unwrap();
            assert_eq!(address(), "192.168.250.1");
        }
    }

    #[tokio::test]
    async fn taking_access_away_works_even_when_it_cannot_be_written() {
        let (door, ..) = far();
        door.change(|book| book.enabled = true).unwrap();
        std::fs::remove_dir_all(door.store.folder()).unwrap();
        assert!(door.take_away(|book| book.enabled = false).is_err(), "the failure is told");
        assert!(!door.book.lock().unwrap().enabled, "and it is off all the same");
        assert!(door.unsaved());
        std::fs::create_dir_all(door.store.folder()).unwrap();
        door.save_again();
        assert!(!door.unsaved());
        assert!(!Book::open(&door.store).unwrap().enabled);
    }

    #[tokio::test]
    async fn an_address_on_the_internet_is_never_called() {
        assert_eq!(find("8.8.8.8").await, Err(Refusal::NotOwnNetwork));
        assert_eq!(find("192.168.1.20:5000").await, Ok(vec!["192.168.1.20:5000".parse().unwrap()]));
        assert_eq!(find("not an address").await, Err(Refusal::BadAddress));
        assert_eq!(find("no-such-computer.invalid").await, Err(Refusal::NoAnswer));
    }
}
