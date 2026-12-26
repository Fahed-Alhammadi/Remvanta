//! The engine's side of direct connections: the switch, the password and the lists, and how
//! a proven caller or host becomes a session. The sockets are in `crate::direct::net`.

use super::*;
use crate::direct::{
    address,
    book::{Book, Caller, HandOver, Recent, Saved},
    channel::Channel,
    nearby::{self, Card, List, Seen, Shown},
    net::{self, Call, Door, Greeting, News, Tell},
    password,
    prove::{Desk, End, OnServer, Proven, Refusal},
};

/// How long a direct session lives without a sign of life from the other side.
const SILENCE: Duration = Duration::from_secs(30);
const SIGN_OF_LIFE: Duration = Duration::from_secs(5);
/// How far ahead the grant of a direct session ends. It only binds the two sides to one
/// number: the two clocks need not agree, and a session is not ended by it.
const GRANT_LIFE: u64 = 24 * 60 * 60;
/// Ticks (seconds) between two looks at this computer's addresses and a taken port.
const LOOK_EVERY: u64 = 10;
/// How long computers on the network are looked for after a page asked. It asks again before.
const SEARCH_FOR: Duration = Duration::from_secs(30);
/// At how many other addresses a saved computer is called.
const MOST_ELSEWHERE: usize = 4;

/// How a session's messages leave this computer.
pub(super) enum Way {
    Server,
    Direct {
        out: mpsc::UnboundedSender<wire::Envelope>,
        /// The other computer's address, for the list of recent connections.
        address: String,
        /// Unix seconds.
        since: u64,
    },
}

impl Way {
    pub(super) fn is_direct(&self) -> bool {
        matches!(self, Way::Direct { .. })
    }

    pub(super) fn name(&self) -> &'static str {
        if self.is_direct() { "direct" } else { "server" }
    }
}

/// What two computers say to each other about a session without a server.
pub(super) fn allowed(kind: &str) -> bool {
    matches!(kind, "rtc.hello" | "rtc.offer" | "rtc.answer" | "rtc.ice" | "lease.renew" | "session.end")
}

/// Whether a message is taken. `session`: whether there is such a session, and whether it is
/// a direct one. `direct`: whether the message came in directly. The two never mix.
pub(super) fn routed(session: Option<bool>, direct: bool, kind: &str) -> bool {
    if direct { session == Some(true) && allowed(kind) } else { session != Some(true) }
}

/// The time a grant's end is compared with. Only a server's grant has one that counts.
pub(super) fn clock(way: &Way, now: u64) -> u64 {
    if way.is_direct() { 0 } else { now }
}

/// Everything of direct connections that the engine holds.
#[derive(Default)]
pub(super) struct Direct {
    door: Option<Arc<Door>>,
    listeners: Vec<tokio::task::JoinHandle<()>>,
    problem: &'static str,
    ticks: u64,
    told: String,
    /// Kept while others on the network can find this computer.
    shown: Option<Shown>,
    /// It could not be done, which the log already says.
    not_shown: bool,
    /// What the log said last that others can find.
    shown_said: Option<Card>,
    search: Option<Search>,
    nearby: List,
}

/// Looking for computers on the network. Ends with this.
struct Search {
    task: tokio::task::JoinHandle<()>,
    until: Instant,
    /// How the last question went; `looking` before the first one had its time.
    problem: &'static str,
    told: Option<(Vec<Nearby>, &'static str)>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Direct {
    /// Closes the port, and waits until it is closed: it may be opened again right after.
    async fn stop(&mut self) {
        self.shown = None;
        for listener in self.listeners.drain(..) {
            listener.abort();
            let _ = listener.await;
        }
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        self.listeners.drain(..).for_each(|l| l.abort());
    }
}

impl Core {
    /// Why this computer cannot be reached directly, or nothing.
    fn direct_possible(&self) -> &'static str {
        if !self.config.can_host {
            return "service";
        }
        #[cfg(target_os = "linux")]
        if !self.config.test_pattern && crate::linux::wayland() {
            return "wayland";
        }
        ""
    }

    /// The door, made the first time it is needed: this computer's id and key for direct
    /// connections. They have nothing to do with the ones a server knows.
    ///
    /// `renew`: a person asked for something that needs them. Only then is a key in secure
    /// hardware that does not answer given up and another made; a chip may be silent for a moment.
    fn door(&mut self, renew: bool) -> Result<Arc<Door>> {
        if let Some(door) = &self.direct.door {
            return Ok(door.clone());
        }
        let store = self.store.direct()?;
        let mut book = Book::open(&store)?;
        let key = match Key::load(&store, self.config.hardware.as_ref()) {
            Some(key) => key,
            None if store.hardware_key().is_some() && !renew => {
                return Err(anyhow!("this computer's secure hardware does not give the key"));
            }
            None => {
                let key = Key::generate(self.config.hardware.as_ref())?;
                if let Err(error) = key.save(&store) {
                    key.destroy();
                    return Err(error);
                }
                // Another key is another computer to everyone else: it gets an id of its own.
                book.device_id = Uuid::new_v4();
                book.replaced = None;
                book.save(&store)?;
                key
            }
        };
        let end = End {
            device_id: book.device_id,
            key: Arc::new(key),
            name: self.config.computer_name.clone(),
            platform: self.config.platform.clone(),
            system: self.config.os_version.clone(),
        };
        let door = Arc::new(Door::open(store, end, book));
        self.direct.door = Some(door.clone());
        Ok(door)
    }

    /// At the start: goes on as it was left, on a computer that used this before.
    pub(super) async fn direct_start(&mut self) {
        if self.store.has_direct() {
            if let Err(error) = self.door(false) {
                log!("direct connections could not be started: {error:#}");
            }
            self.direct_listen().await;
        }
    }

    fn direct_tell(&self) -> Tell {
        let internal = self.internal.clone();
        Arc::new(move |news| drop(internal.send(Internal::Direct(news))))
    }

    /// Opens or closes the port, as the switch says, and lets others find this computer or not.
    async fn direct_listen(&mut self) {
        self.direct_open_port().await;
        self.direct_show();
    }

    /// Lets others on the network find this computer while they can connect to it, and only then.
    fn direct_show(&mut self) {
        let card = self.direct.door.as_ref().filter(|_| !self.config.trial && !self.direct.listeners.is_empty()).and_then(|door| {
            let book = door.book.lock().expect("book");
            let card =
                Card { device_id: door.end.device_id, name: door.end.name.clone(), platform: door.end.platform.clone(), port: book.port };
            book.discoverable.then_some(card)
        });
        if self.direct.shown.as_ref().is_some_and(|shown| Some(&shown.card) == card.as_ref()) {
            return;
        }
        self.direct.shown = None;
        let Some(card) = card else {
            self.direct.shown_said = None;
            return;
        };
        match Shown::start(card.clone()) {
            Ok(shown) => {
                self.direct.shown = Some(shown);
                self.direct.not_shown = false;
                // It may be started again and again; said once.
                if self.direct.shown_said.replace(card.clone()) != Some(card) {
                    log!("direct: others on this network can find this computer");
                }
            }
            // Tried again; said once.
            Err(error) if !self.direct.not_shown => {
                self.direct.not_shown = true;
                log!("direct: others cannot find this computer: {error}");
            }
            Err(_) => {}
        }
    }

    pub(super) fn direct_discoverable(&mut self, enabled: bool) {
        if enabled {
            self.direct_change(|book| book.discoverable = true);
        } else {
            self.direct_take_away(|book| book.discoverable = false);
        }
        self.direct_show();
        self.emit_direct();
    }

    /// Looks for computers for a while. Asked again, it goes on.
    pub(super) fn direct_search(&mut self) {
        if self.config.trial {
            return;
        }
        let until = Instant::now() + SEARCH_FOR;
        if let Some(search) = self.direct.search.as_mut().filter(|search| !search.task.is_finished()) {
            search.until = until;
            // Whoever asks may be new, and has heard nothing yet.
            search.told = None;
            return self.emit_found();
        }
        let internal = self.internal.clone();
        let tell = Arc::new(move |seen| drop(internal.send(Internal::Seen(seen))));
        self.direct.search = Some(Search { task: tokio::spawn(nearby::look(tell)), until, problem: "looking", told: None });
        // What a page still shows may be from an hour ago.
        self.emit_found();
    }

    pub(super) fn direct_seen(&mut self, seen: Seen) {
        match seen {
            Seen::Computer(one) => self.direct.nearby.heard(one, Instant::now()),
            Seen::Asked(problem) => {
                if let Some(search) = &mut self.direct.search {
                    search.problem = problem;
                }
            }
        }
    }

    /// Says who was found, when that changed.
    fn emit_found(&mut self) {
        let Some(search) = &mut self.direct.search else { return };
        let known: Vec<Uuid> = self.direct.door.as_ref().map_or_else(Vec::new, |door| {
            let book = door.book.lock().expect("book");
            book.saved.iter().map(|s| s.device_id).chain([book.device_id]).collect()
        });
        let mut items = self.direct.nearby.each();
        items.retain(|one| !known.contains(&one.device_id));
        items.sort_by_key(|one| (one.name.to_lowercase(), one.device_id));
        let now = (items, search.problem);
        if search.told.as_ref() == Some(&now) {
            return;
        }
        search.told = Some(now.clone());
        self.emit(Event::DirectFound { items: now.0, problem: now.1.to_owned() });
    }

    async fn direct_open_port(&mut self) {
        self.direct.stop().await;
        self.direct.problem = "";
        let Some(door) = self.direct.door.clone() else { return };
        let (enabled, port) = {
            let book = door.book.lock().expect("book");
            (book.enabled, book.port)
        };
        if !enabled || !door.has_password() || !self.direct_possible().is_empty() {
            return;
        }
        match net::bind(port, self.config.trial) {
            // A trial shows that the port can be had. Nobody is let in, so nobody is answered.
            Ok(sockets) if self.config.trial => {
                let held = |socket| {
                    tokio::spawn(async move {
                        let _held: std::net::TcpListener = socket;
                        std::future::pending::<()>().await;
                    })
                };
                self.direct.listeners = sockets.into_iter().map(held).collect();
                log!("direct: port {port} can be opened");
            }
            Ok(sockets) => {
                let tell = self.direct_tell();
                self.direct.listeners =
                    sockets.into_iter().map(|socket| tokio::spawn(net::listen(socket, door.clone(), tell.clone()))).collect();
                log!("direct: other computers can connect on port {port}");
            }
            Err(error) => {
                // A trial tells apart whether another program has the port: that is not the new
                // version's fault. Windows says "not allowed" when the other one wants it alone.
                let taken = matches!(error.kind(), std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied);
                self.direct.problem = if self.config.trial && !taken { "" } else { "port_taken" };
                log!("direct: port {port} could not be opened: {error}");
            }
        }
    }

    pub(super) fn emit_direct(&mut self) {
        // The door may have opened after the server's list came.
        self.pin_proven();
        let possible = self.direct_possible().to_owned();
        let event = match &self.direct.door {
            None => Event::Direct {
                possible,
                enabled: false,
                has_password: false,
                port: address::PORT,
                discoverable: true,
                listening: false,
                problem: String::new(),
                addresses: Vec::new(),
                callers: Vec::new(),
                saved: Vec::new(),
                recent: Vec::new(),
            },
            Some(door) => {
                let book = door.book.lock().expect("book");
                Event::Direct {
                    possible,
                    enabled: book.enabled,
                    has_password: door.has_password(),
                    port: book.port,
                    discoverable: book.discoverable,
                    listening: !self.direct.listeners.is_empty(),
                    problem: self.direct.problem.to_owned(),
                    addresses: address::here().iter().map(ToString::to_string).collect(),
                    callers: book
                        .callers
                        .iter()
                        .map(|c| Known {
                            device_id: c.device_id,
                            name: c.name.clone(),
                            platform: c.platform.clone(),
                            address: c.address.clone(),
                            last_used: c.last_used,
                            system: String::new(),
                            on_server: None,
                        })
                        .collect(),
                    saved: book
                        .saved
                        .iter()
                        .map(|s| Known {
                            device_id: s.device_id,
                            name: s.name.clone(),
                            platform: s.platform.clone(),
                            address: s.address.clone(),
                            last_used: 0,
                            system: s.system.clone(),
                            on_server: joined(s, &self.server_keys, &self.pins),
                        })
                        .collect(),
                    recent: Recent::all(&door.store),
                }
            }
        };
        self.direct.told = serde_json::to_string(&event).unwrap_or_default();
        self.emit(event);
    }

    /// Once a second: a port that was taken is tried again, and new addresses are told.
    pub(super) async fn direct_tick(&mut self) {
        self.direct.ticks += 1;
        self.direct.nearby.forget(Instant::now());
        if self.direct.search.as_ref().is_some_and(|search| Instant::now() > search.until) {
            self.direct.search = None;
        }
        self.emit_found();
        // Every second: what others send it is not to pile up for long.
        if self.direct.shown.as_mut().is_some_and(|shown| !shown.alive()) {
            self.direct.shown = None;
            self.direct_show();
        }
        if !self.direct.ticks.is_multiple_of(LOOK_EVERY) || !self.store.has_direct() {
            return;
        }
        if self.direct.door.is_none() {
            if self.door(false).is_err() {
                return;
            }
            self.direct_listen().await;
            self.emit_direct();
        }
        if let Some(door) = &self.direct.door {
            door.save_again();
        }
        if !self.direct.problem.is_empty() {
            self.direct_listen().await;
        }
        self.direct_show();
        let addresses: Vec<String> = address::here().iter().map(ToString::to_string).collect();
        let list = serde_json::to_string(&addresses).unwrap_or_default();
        if !self.direct.told.contains(&format!("\"addresses\":{list}")) {
            self.emit_direct();
        }
    }

    fn direct_change(&mut self, how: impl FnOnce(&mut Book)) -> bool {
        match self.door(true).and_then(|door| door.change(how)) {
            Ok(()) => true,
            Err(error) => {
                self.error("STORAGE", &format!("Could not save the setting: {error:#}"), None);
                false
            }
        }
    }

    /// A change that takes access away. It holds even when it cannot be written.
    fn direct_take_away(&mut self, how: impl FnOnce(&mut Book)) {
        if let Some(door) = self.direct.door.clone()
            && let Err(error) = door.take_away(how)
        {
            self.error("STORAGE", &format!("It is done, but could not be saved yet: {error:#}"), None);
        }
    }

    /// Ends the direct sessions in which this computer is used by others, all or one's.
    fn direct_end_hosted(&mut self, by: Option<Uuid>, detail: &str) {
        let open: Vec<Uuid> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.role == "host" && s.way.is_direct() && by.is_none_or(|id| s.peer.device_id == id))
            .map(|(id, _)| *id)
            .collect();
        for id in open {
            self.end(id, detail);
        }
    }

    pub(super) async fn direct_host(&mut self, enabled: bool) {
        if enabled && !self.door(false).is_ok_and(|door| door.has_password()) {
            self.error("PASSWORD_NEEDED", "Set a password first.", None);
            return self.emit_direct();
        }
        let possible = self.direct_possible();
        if enabled && !possible.is_empty() {
            self.error("NOT_POSSIBLE", "Other computers cannot connect directly to this one.", None);
            return self.emit_direct();
        }
        if enabled {
            self.direct_change(|book| book.enabled = true);
            self.direct_listen().await;
        } else {
            self.direct_take_away(|book| book.enabled = false);
            self.direct.stop().await;
            self.direct_end_hosted(None, "unattended_off");
        }
        self.emit_direct();
    }

    pub(super) async fn direct_password(&mut self, password: &str, forget: bool) {
        let set = password::make(password).and_then(|file| self.door(true)?.set_password(file));
        self.direct_password_set(set, forget).await;
    }

    async fn direct_password_set(&mut self, set: Result<()>, forget: bool) {
        if let Err(error) = set {
            self.error("PASSWORD_NOT_SET", &format!("The password was not set: {error:#}."), None);
            return self.emit_direct();
        }
        log!("direct: the password was changed{}", if forget { ", and the known computers were removed" } else { "" });
        if forget {
            self.direct_take_away(|book| book.callers.clear());
            self.direct_end_hosted(None, "unattended_off");
        }
        self.direct_listen().await;
        self.emit_direct();
    }

    /// The same with the password's record, made by the administrator's program: the password
    /// itself never comes here.
    pub(super) async fn direct_password_file(&mut self, file: password::PasswordFile, forget: bool) {
        let set = self.door(true).and_then(|door| door.set_password(file));
        self.direct_password_set(set, forget).await;
    }

    /// Which key this program has, for one that hands over to it.
    pub(super) fn direct_key(&mut self) {
        match self.door(true) {
            Ok(door) => self.emit(Event::DirectKey { public_key: protocol::encode(&door.end.key.public_key()) }),
            Err(error) => self.error("NO_KEY", &format!("This computer could not make a device key: {error:#}"), None),
        }
    }

    /// Hands everything over to the program on this computer that has this key.
    pub(super) fn direct_give(&mut self, public_key: &str) {
        let given = self.door(false).and_then(|door| {
            let (_, password) = door.password().ok_or_else(|| anyhow!("no password is set"))?;
            let new = protocol::decode(public_key)?;
            protocol::parse_public_key(&new)?;
            let book = door.book.lock().expect("book").clone();
            Ok(HandOver {
                device_id: book.device_id,
                port: book.port,
                enabled: book.enabled,
                discoverable: book.discoverable,
                password,
                callers: book.callers,
                old_public_key: protocol::encode(&door.end.key.public_key()),
                signature: door.end.key.sign(&protocol::direct::replaced_message(book.device_id, &new))?,
            })
        });
        match given {
            Ok(given) => self.emit(Event::DirectGiven { given: Box::new(given) }),
            Err(error) => self.error("NOT_GIVEN", &format!("Direct connections were not handed over: {error:#}"), None),
        }
    }

    /// Takes over what another program on this computer had.
    pub(super) async fn direct_take(&mut self, given: HandOver) {
        let taken = self.door(true).and_then(|door| given.take(&door.store, &door.end.key.public_key()));
        if let Err(error) = taken {
            return self.error("NOT_TAKEN", &format!("Direct connections were not taken over: {error:#}"), None);
        }
        // Read again from the folder: this computer now has the id the other program had.
        self.direct.stop().await;
        self.direct.door = None;
        self.direct_start().await;
        log!("direct: took over from the app");
        self.emit_direct();
    }

    pub(super) async fn direct_port(&mut self, port: u16) {
        if port != 0 && self.direct_change(|book| book.port = port) {
            self.direct_listen().await;
        }
        self.emit_direct();
    }

    pub(super) fn direct_forget(&mut self, device_id: Uuid) {
        self.direct_take_away(|book| book.callers.retain(|c| c.device_id != device_id));
        self.direct_end_hosted(Some(device_id), "unattended_off");
        self.emit_direct();
    }

    pub(super) fn direct_saved(&mut self, device_id: Uuid, name: &str, address: &str) {
        if address::parse(address).is_none() {
            return self.direct_failed(address.to_owned(), Some(device_id), &Refusal::BadAddress);
        }
        self.direct_change(|book| {
            if let Some(saved) = book.saved.iter_mut().find(|s| s.device_id == device_id) {
                saved.address = address.trim().to_owned();
                if !name.trim().is_empty() {
                    saved.name = name.trim().chars().take(64).collect();
                }
            }
        });
        self.emit_direct();
    }

    pub(super) fn direct_remove(&mut self, device_id: Uuid) {
        self.direct_change(|book| book.saved.retain(|s| s.device_id != device_id));
        self.emit_direct();
    }

    /// Opens a saved computer again, with this computer's key.
    pub(super) fn direct_open(&mut self, device_id: Uuid, capabilities: Vec<String>) {
        let saved = self.direct.door.as_ref().and_then(|door| {
            let book = door.book.lock().expect("book");
            book.saved.iter().find(|s| s.device_id == device_id).cloned()
        });
        match saved {
            Some(saved) => self.direct_call(Call::Known(saved), capabilities),
            None => self.direct_failed(String::new(), Some(device_id), &Refusal::NotKnown),
        }
    }

    pub(super) fn direct_connect(&mut self, address: String, password: crate::direct::Secret, capabilities: Vec<String>) {
        self.direct_call(Call::Password { address, password }, capabilities);
    }

    fn direct_call(&mut self, call: Call, capabilities: Vec<String>) {
        let (address, device_id) = match &call {
            Call::Known(saved) => (saved.address.clone(), Some(saved.device_id)),
            Call::Password { address, .. } => (address.trim().to_owned(), None),
        };
        let me = match self.door(true) {
            Ok(door) => door.end.clone(),
            Err(error) => {
                log!("direct: no identity: {error:#}");
                return self.direct_failed(address, device_id, &Refusal::Broken);
            }
        };
        let tell = self.direct_tell();
        // A saved computer may have a new address. Where one with its id was found is only a claim,
        // so the saved address comes first, and whoever answers elsewhere must have the saved key.
        let mut elsewhere = device_id.map_or_else(Vec::new, |id| self.direct.nearby.addresses(id));
        elsewhere.retain(|other| *other != address);
        elsewhere.truncate(MOST_ELSEWHERE);
        let again = match &call {
            Call::Known(saved) => Some(saved.clone()),
            Call::Password { .. } => None,
        };
        tokio::spawn(async move {
            let connected = |(channel, proven), address| News::Connected { channel: Box::new(channel), proven: Box::new(proven), address };
            let mut failed = match net::call(me.clone(), call, capabilities.clone()).await {
                Ok(both) => return tell(connected(both, address)),
                Err(refusal) => (address, refusal),
            };
            for other in elsewhere {
                let Some(saved) = again.as_ref().filter(|_| !its_own_word(&failed.1)) else { break };
                log!("direct: {} is called at {other}, where it was found", failed.0);
                match net::call(me.clone(), Call::Known(Saved { address: other.clone(), ..saved.clone() }), capabilities.clone()).await {
                    Ok(both) => return tell(connected(both, other)),
                    Err(refusal) if its_own_word(&refusal) => failed = (other, refusal),
                    // What is wrong at the saved address says more than what a stranger did.
                    Err(_) => {}
                }
            }
            tell(News::Failed { address: failed.0, device_id, refusal: failed.1 });
        });
    }

    fn direct_failed(&self, address: String, device_id: Option<Uuid>, refusal: &Refusal) {
        log!("direct: no connection to {address}: {}", refusal.code());
        self.emit(Event::DirectFailed { address, device_id, code: refusal.code().into(), wait: refusal.wait() });
    }

    pub(super) async fn direct_news(&mut self, news: News) {
        match news {
            News::Caller { channel, proven, from } => self.direct_caller(*channel, *proven, from).await,
            News::Connected { channel, proven, address } => self.direct_connected(*channel, *proven, address).await,
            News::Refused { from, code } => {
                self.direct_refused(String::new(), from.to_string(), code);
                self.emit_direct();
            }
            News::Failed { address, device_id, refusal } => self.direct_failed(address, device_id, &refusal),
            News::Said(id, envelope) => self.direct_said(id, envelope).await,
            News::Gone(id) => {
                if self.sessions.get(&id).is_some_and(|s| s.way.is_direct()) {
                    self.close(id, "ended", "connection_lost");
                }
            }
        }
    }

    pub(super) fn direct_note(&self, name: String, address: String, at: u64, seconds: u64, result: &str) {
        if let Some(door) = &self.direct.door {
            Recent::add(&door.store, Recent { at, name, address, seconds, result: result.into() });
        }
    }

    /// Keeps that a caller was turned away. The same again within ten minutes is not kept, so
    /// that knocking does not push the rest off the list. Wrong passwords are few enough.
    fn direct_refused(&self, name: String, address: String, code: &str) {
        let Some(door) = &self.direct.door else { return };
        let now = now_unix();
        let same = |r: &Recent| r.address == address && r.result == code && now.saturating_sub(r.at) < 600;
        if code == "wrong_password" || !Recent::all(&door.store).iter().any(same) {
            log!("direct: a caller from {address} was not let in: {code}");
            self.direct_note(name, address, now, 0, code);
        }
    }

    /// Someone proved who they are. Let in, unless this computer is taken.
    async fn direct_caller(&mut self, channel: Channel<tokio::net::TcpStream>, mut proven: Proven, from: std::net::IpAddr) {
        let Some(door) = self.direct.door.clone() else { return };
        let id = proven.peer.device_id;
        // Looked at again here: the switch, the list or the password may have changed while the
        // caller was proving itself.
        if self.direct.listeners.is_empty() || !door.lets_in(&proven) {
            return;
        }
        let caller = Caller {
            device_id: id,
            public_key: proven.peer.public_key.clone(),
            name: proven.peer.name.clone(),
            platform: proven.peer.platform.clone(),
            last_used: now_unix(),
            address: from.to_string(),
        };
        self.direct_change(|book| {
            book.callers.retain(|c| c.device_id != id);
            book.callers.push(caller);
        });
        // The same computer connecting again takes the place of its own old session.
        self.direct_end_hosted(Some(id), "connection_lost");
        if self.sessions.values().any(|s| s.role == "host") {
            self.direct_refused(proven.peer.name.clone(), from.to_string(), "busy");
            tokio::spawn(net::busy(channel));
            return self.emit_direct();
        }
        proven.expires_at = now_unix() + GRANT_LIFE;
        let greet = Some(Greeting { end: door.end.clone(), proven: proven_again(&proven), on_server: self.on_server(&channel, &door.end) });
        self.direct_session("host", channel, proven, from.to_string(), greet).await;
        self.emit_direct();
    }

    async fn direct_connected(&mut self, channel: Channel<tokio::net::TcpStream>, proven: Proven, address: String) {
        let Some(door) = self.direct.door.clone() else { return };
        if let Err(refusal) = door.keep(&proven, &address, self.direct.nearby.addresses(proven.peer.device_id).contains(&address)) {
            return self.direct_failed(address, Some(proven.peer.device_id), &refusal);
        }
        self.pin_proven();
        self.emit_direct();
        self.direct_session("controller", channel, proven, address, None).await;
    }

    /// This computer's word for which computer of its server it is, for a caller that is let in.
    fn on_server(&self, channel: &Channel<tokio::net::TcpStream>, end: &End) -> Option<OnServer> {
        let (id, key) = (self.identity.device_id?, self.key.as_ref()?);
        OnServer::say(channel.hash(), end.device_id, id, key)
            .inspect_err(|error| log!("direct: the server's key gave no signature: {error:#}"))
            .ok()
    }

    /// The server's list came: what the saved computers said of themselves is looked at again.
    pub(super) fn direct_listed(&mut self, items: &[Value]) {
        let keys = items.iter().filter_map(|d| Some((Uuid::parse_str(d["id"].as_str()?).ok()?, d["public_key"].as_str()?.to_owned())));
        let keys = keys.collect();
        if self.server_keys != keys {
            self.server_keys = keys;
            self.pin_proven();
            if self.direct.door.is_some() {
                self.emit_direct();
            }
        }
    }

    /// Keeps the key a saved computer proved to have on the server, as if it had been met through
    /// the server: from then on no server can name another key for it.
    fn pin_proven(&mut self) {
        let Some(door) = &self.direct.door else { return };
        let new = newly_proven(&door.book.lock().expect("book").saved, &self.server_keys, &self.pins);
        if new.is_empty() {
            return;
        }
        self.pins.extend(new);
        if let Err(error) = self.store.save_pins(&self.pins) {
            log!("direct: a proven key could not be written: {error:#}");
        }
    }

    /// Both sides proved themselves: from here on it is a session like any other.
    async fn direct_session(
        &mut self,
        role: &'static str,
        channel: Channel<tokio::net::TcpStream>,
        proven: Proven,
        address: String,
        greet: Option<Greeting>,
    ) {
        let Some(door) = self.direct.door.clone() else { return };
        let (Ok(peer_key), Ok(own_nonce)) = (protocol::decode(&proven.peer.public_key), protocol::random()) else { return };
        let (id, own, peer) = (proven.session_id, door.end.device_id, proven.peer.device_id);
        if self.sessions.contains_key(&id) {
            return;
        }
        let (host, controller) = if role == "host" { (own, peer) } else { (peer, own) };
        let grant = Grant {
            session_id: id,
            host_device_id: host,
            controller_device_id: controller,
            capabilities: proven.capabilities,
            policy_revision: 0,
            grant_expiry: proven.expires_at,
        };
        let (out, outgoing) = mpsc::unbounded_channel();
        let way = Way::Direct { out, address, since: now_unix() };
        let own = Own { device_id: own, key: door.end.key.clone() };
        let mut live = Live::new(role, grant, proven.peer, peer_key, own, way, own_nonce);
        // Both sides proved themselves to each other, by the password or by keys that did before.
        live.trust = protocol::Trust::Verified;
        live.unattended = role == "host";
        live.lease_until = Instant::now() + SILENCE;
        live.renew_every = SIGN_OF_LIFE;
        log!("session {id}: direct, this computer is the {role}, with {}", live.grant.capabilities.join(" "));
        self.sessions.insert(id, live);
        tokio::spawn(net::carry(channel, id, greet, outgoing, self.direct_tell()));
        self.emit_session(id, "");
        self.send("rtc.hello", id, json!({"nonce": protocol::encode(&own_nonce)}));
    }

    async fn direct_said(&mut self, id: Uuid, envelope: wire::Envelope) {
        let session = self.sessions.get(&id).map(|s| s.way.is_direct());
        if envelope.session_id != Some(id) || !routed(session, true, &envelope.kind) {
            return;
        }
        let Some(s) = self.sessions.get_mut(&id) else { return };
        match envelope.kind.as_str() {
            "lease.renew" => s.lease_until = Instant::now() + SILENCE,
            "session.end" => {
                let who = if s.role == "host" { "ended_by_controller" } else { "ended_by_host" };
                let reason = crate::ending::final_reason(who, envelope.payload["detail"].as_str().unwrap_or(""));
                self.close(id, "ended", &reason);
            }
            _ => self.signal(envelope).await,
        }
    }
}

/// The computer of the server a saved one is shown as. Not when that one is known by another key
/// than it proved: the two are then not the same, whatever the server lists now.
fn joined(saved: &Saved, listed: &HashMap<Uuid, String>, pins: &HashMap<Uuid, Pin>) -> Option<Uuid> {
    let id = saved.on_server(listed)?;
    pins.get(&id).is_none_or(|pin| Some(&pin.public_key) == listed.get(&id)).then_some(id)
}

fn newly_proven(saved: &[Saved], listed: &HashMap<Uuid, String>, pins: &HashMap<Uuid, Pin>) -> Vec<(Uuid, Pin)> {
    let proven = saved.iter().filter_map(|s| Some((s.on_server(listed)?, s)));
    let new = proven.filter(|(id, _)| !pins.contains_key(id));
    new.map(|(id, s)| (id, Pin { public_key: listed[&id].clone(), name: s.name.clone(), verified: false, hosted: false })).collect()
}

/// Whether the called computer itself said no: calling it elsewhere would not change that.
fn its_own_word(refusal: &Refusal) -> bool {
    matches!(refusal, Refusal::Busy | Refusal::NotKnown | Refusal::TooMany(_))
}

/// What the greeting needs of a proven caller; the rest stays with the session.
fn proven_again(proven: &Proven) -> Proven {
    Proven {
        peer: proven.peer.clone(),
        capabilities: proven.capabilities.clone(),
        system: String::new(),
        session_id: proven.session_id,
        expires_at: proven.expires_at,
        by_password: proven.by_password,
        round: proven.round,
        on_server: None,
        at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_kept_once_it_is_proven_and_never_changed_by_the_server() {
        use remvanta_protocol::{DeviceKey, direct::server_message, encode};
        let (key, other, direct, id) = (DeviceKey::generate().unwrap(), DeviceKey::generate().unwrap(), Uuid::new_v4(), Uuid::new_v4());
        let (proven, false_one) = (encode(&key.public_key()), encode(&other.public_key()));
        let on_server = crate::direct::book::ServerProof {
            device_id: id,
            hash: encode(&[7; 64]),
            signature: key.sign(&server_message(&[7; 64], direct, id)),
        };
        let saved = [Saved {
            device_id: direct,
            public_key: "direct key".into(),
            name: "Office PC".into(),
            platform: "linux".into(),
            address: "192.168.1.20".into(),
            system: String::new(),
            on_server: Some(on_server),
        }];
        let listed = HashMap::from([(id, proven.clone())]);
        let new = newly_proven(&saved, &listed, &HashMap::new());
        assert_eq!((new.len(), new[0].0, new[0].1.public_key.as_str(), new[0].1.verified), (1, id, proven.as_str(), false));
        let pins: HashMap<Uuid, Pin> = new.into_iter().collect();
        // The server lists another key later: what was kept stays, and a session with it is refused (grant.rs).
        let swapped = HashMap::from([(id, false_one)]);
        assert!(newly_proven(&saved, &swapped, &pins).is_empty());
        assert!(newly_proven(&saved, &swapped, &HashMap::new()).is_empty(), "a key that was not proven is not kept");
        assert!(newly_proven(&saved, &listed, &pins).is_empty(), "kept once");
        assert_eq!(joined(&saved[0], &listed, &HashMap::new()), Some(id));
        assert_eq!(joined(&saved[0], &listed, &pins), Some(id));
        // Met through the server under a false key first: never shown as one, and the first key is not replaced.
        let wrong = HashMap::from([(id, Pin { public_key: swapped[&id].clone(), name: String::new(), verified: false, hosted: false })]);
        assert_eq!(joined(&saved[0], &listed, &wrong), None);
        assert!(newly_proven(&saved, &listed, &wrong).is_empty());
        assert!(newly_proven(&[], &listed, &HashMap::new()).is_empty());
    }

    #[test]
    fn only_session_messages_come_in_directly() {
        for kind in ["rtc.hello", "rtc.offer", "rtc.answer", "rtc.ice", "lease.renew", "session.end"] {
            assert!(routed(Some(true), true, kind), "{kind}");
        }
        for kind in [
            "session.authorized",
            "session.requested",
            "session.ended",
            "session.revoked",
            "relay.credentials",
            "lease.renewed",
            "error",
            "rtc.state",
            "",
        ] {
            assert!(!routed(Some(true), true, kind), "{kind}");
        }
    }

    #[test]
    fn the_two_ways_never_mix() {
        assert!(!routed(Some(false), true, "rtc.offer"), "a direct message for a session of the server");
        assert!(!routed(None, true, "rtc.offer"), "a direct message for no session");
        for kind in ["rtc.offer", "session.ended", "session.authorized", "lease.renewed"] {
            assert!(!routed(Some(true), false, kind), "the server about a direct session: {kind}");
            assert!(routed(Some(false), false, kind) && routed(None, false, kind), "{kind}");
        }
    }

    #[test]
    fn a_wrong_clock_does_not_stop_a_direct_session() {
        // The other computer's clock is years behind, so its grant looks long expired here.
        let (out, _) = mpsc::unbounded_channel();
        let direct = Way::Direct { out, address: String::new(), since: 0 };
        assert_eq!(clock(&direct, 1_900_000_000), 0);
        assert_eq!(clock(&Way::Server, 1_900_000_000), 1_900_000_000);
    }

    #[tokio::test]
    async fn a_port_that_was_closed_can_be_opened_again_at_once() {
        let dir = std::env::temp_dir().join(format!("remvanta-reopen-{}", Uuid::new_v4()));
        let store = Store::open(&dir).unwrap();
        let book = Book::open(&store).unwrap();
        let key = Arc::new(Key::generate(None).unwrap());
        let door = Arc::new(Door::open(
            store,
            End { device_id: book.device_id, key, name: "PC".into(), platform: "linux".into(), system: String::new() },
            book,
        ));
        let port = net::bind(0, false).unwrap()[0].local_addr().unwrap().port();
        let mut direct = Direct::default();
        for _ in 0..20 {
            let tell: Tell = Arc::new(|_| ());
            let sockets = net::bind(port, false).expect("closed before it is opened again");
            direct.listeners = sockets.into_iter().map(|s| tokio::spawn(net::listen(s, door.clone(), tell.clone()))).collect();
            tokio::task::yield_now().await;
            direct.stop().await;
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_password_is_never_printed() {
        let command: Command = serde_json::from_str(r#"{"cmd":"direct_password","password":"correct horse","forget":true}"#).unwrap();
        assert!(matches!(&command, Command::DirectPassword { password, forget: true } if password.0 == "correct horse"));
        assert!(!format!("{command:?}").contains("horse"));
    }
}
