//! A session with two paths, as the computer that is used sees it. The server and the page are
//! played: the tunnel is a real connection with real keys, WebRTC is what the test says it does.

use ed25519_dalek::Signer as _;
use remvanta_protocol::DeviceKey;

use super::*;
use crate::{
    outbox::Dated,
    testfolder::TestFolder,
    testtunnel::{Line, Page, Server, soon},
    tunnel::{CLIPBOARD, CONTROL, FILE_BYTES, FILE_TEXT, PICTURE, SOUND},
};

const ALL: &[&str] = &["view", "control", "clipboard", "files"];
const CLICK: &str = r#"{"t":"button","button":"left","down":true,"x":0.5,"y":0.5}"#;

fn key(code: &str) -> String {
    format!(r#"{{"t":"key","code":"{code}","down":true}}"#)
}

struct Bench {
    // What works in the folder ends before it.
    core: Core,
    internal: mpsc::UnboundedReceiver<Internal>,
    said: mpsc::UnboundedReceiver<Dated>,
    server: Server,
    page: Page,
    id: Uuid,
    grant: Grant,
    /// Everything the server was told, in order.
    told: Vec<(String, Value)>,
    events: Arc<std::sync::Mutex<Vec<Event>>>,
    folder: TestFolder,
}

impl Bench {
    /// A computer that was just told about a session with these rights.
    async fn new(capabilities: &[&str], refuse: Option<u16>) -> Bench {
        let folder = TestFolder::new("paths");
        let server = Server::start(refuse).await;
        let (page, id, own) = (Page::new(), Uuid::from_u128(9), Uuid::from_u128(1));
        let mut config = super::super::refused_tests::config(&folder.join("state"), None);
        config.input = InputMode::Log(folder.join("input"));
        config.clipboard = ClipboardMode::File(folder.join("clipboard"));
        config.files_dir = Some(folder.join("received"));
        let signer = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let store = Store::open(&config.state_dir).unwrap();
        store.save_key(&DeviceKey::generate().unwrap()).unwrap();
        let identity = Identity {
            server: server.address.clone(),
            organization: "Home".into(),
            signing_key: protocol::encode(signer.verifying_key().as_bytes()),
            device_id: Some(own),
            device_name: "Office PC".into(),
            unattended: false,
            no_files: false,
        };
        store.save_identity(&identity).unwrap();
        let events: Arc<std::sync::Mutex<Vec<Event>>> = Arc::default();
        let heard = events.clone();
        let mut core = Core::new(config, store, Arc::new(move |event| heard.lock().unwrap().push(event)), None);
        core.device_token = Some("a-token".into());
        let internal = core.internal_rx.take().unwrap();
        let said = core.outbox.open();

        let capabilities: Vec<String> = capabilities.iter().map(|c| c.to_string()).collect();
        let expiry = now_unix() + 3600;
        let grant = Grant {
            session_id: id,
            host_device_id: own,
            controller_device_id: page.device,
            capabilities: capabilities.clone(),
            policy_revision: 3,
            grant_expiry: expiry,
        };
        let time = |at: u64| {
            time::OffsetDateTime::from_unix_timestamp(at as i64).unwrap().format(&time::format_description::well_known::Rfc3339).unwrap()
        };
        let authorized = json!({
            "role": "host",
            "authorization": {
                "v": 1, "session_id": id, "host_device_id": own, "controller_device_id": page.device, "capabilities": capabilities,
                "policy_revision": 3, "grant_expires_at": time(expiry),
                "signature": protocol::encode(&signer.sign(&grant.message()).to_bytes()),
            },
            "peer": {
                "device_id": page.device, "name": "Browser", "public_key": protocol::encode(&page.key.public_key()), "key_fingerprint": "",
                "verification_code": "", "key_protection": "software", "platform": "browser",
            },
            "user": {"id": Uuid::from_u128(5), "name": "Sam"},
            "lease_expires_at": time(now_unix() + 60), "lease_renew_seconds": 10, "ice_servers": [],
        });
        core.approved.insert(id, Asked { controller: page.device, capabilities, since: Instant::now() });
        core.signal(wire::Envelope::new("session.authorized", Some(id), authorized)).await;
        assert!(core.sessions.contains_key(&id), "the session began");
        Bench { core, internal, said, server, page, id, grant, told: Vec::new(), events, folder }
    }

    async fn hello(&mut self, more: Value) {
        let mut hello = json!({"nonce": protocol::encode(&self.page.nonce)});
        hello.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.signal("rtc.hello", hello).await;
    }

    async fn signal(&mut self, kind: &str, payload: Value) {
        self.core.signal(wire::Envelope::new(kind, Some(self.id), payload)).await;
    }

    /// Lets the session loop do what is waiting for it, for this long.
    async fn run(&mut self, time: Duration) {
        let end = tokio::time::Instant::now() + time;
        while let Ok(Some(event)) = tokio::time::timeout_at(end, self.internal.recv()).await {
            self.core.internal(event).await;
        }
        self.told.extend(std::iter::from_fn(|| self.said.try_recv().ok()).map(|(_, e)| (e.kind, e.payload)));
    }

    /// Runs the session loop until this is true.
    async fn until(&mut self, what: &str, done: impl Fn(&Bench) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(
                Instant::now() < end,
                "{what} did not happen; the server was told {:?}",
                self.told.iter().map(|t| &t.0).collect::<Vec<_>>()
            );
            self.run(Duration::from_millis(20)).await;
        }
    }

    fn all(&self, kind: &str) -> Vec<Value> {
        self.told.iter().filter(|(k, _)| k == kind).map(|(_, payload)| payload.clone()).collect()
    }

    fn offer(&self) -> Option<wire::TunnelDescription> {
        self.all("tunnel.offer").pop().map(|offer| serde_json::from_value(offer).unwrap())
    }

    /// Takes the newest offer and its connection. The answer is not sent yet.
    async fn offered(&mut self, n: u32) -> (wire::TunnelDescription, Line) {
        self.until("the offer", |b| b.offer().is_some_and(|offer| offer.n == n)).await;
        let host_key = self.core.key.as_ref().unwrap().public_key();
        let (answer, keys) = self.page.answer(&self.offer().unwrap(), &self.grant, &host_key, n - 1);
        let end = self.server.end().await;
        assert!(end.path.ends_with(&format!("?session={}&n={n}", self.id)), "{}", end.path);
        (answer, Line { end, keys })
    }

    async fn answer(&mut self, answer: &wire::TunnelDescription) {
        self.signal("tunnel.answer", serde_json::to_value(answer).unwrap()).await;
    }

    /// A tunnel on which the page said its first word.
    async fn tunnel(&mut self, n: u32, path: &str, m: u64) -> Line {
        let (answer, mut line) = self.offered(n).await;
        self.answer(&answer).await;
        line.control(&word(path, m)).await;
        self.until("the first word", |b| b.paths().is_some_and(|p| p.up)).await;
        line
    }

    /// A session that runs through the tunnel.
    async fn running(capabilities: &[&str]) -> (Bench, Line) {
        let mut bench = Bench::new(capabilities, None).await;
        bench.hello(json!({"tunnel": 1})).await;
        let line = bench.tunnel(1, "tunnel", 1).await;
        (bench, line)
    }

    fn live(&self) -> &Live {
        &self.core.sessions[&self.id]
    }

    fn paths(&self) -> Option<&Paths> {
        self.core.sessions.get(&self.id)?.paths.as_ref()
    }

    /// Something that WebRTC says.
    async fn rtc(&mut self, event: RtcEvent) {
        self.core.rtc(self.id, Way::Rtc, event).await;
        self.run(Duration::from_millis(1)).await;
    }

    async fn rtc_is(&mut self, state: PeerConnectionState) {
        self.core.sessions.get_mut(&self.id).unwrap().verified = true;
        self.rtc(RtcEvent::State(state)).await;
    }

    async fn rtc_says(&mut self, message: &str) {
        self.rtc(RtcEvent::Message(message.as_bytes().to_vec())).await;
    }

    /// The input this computer applied, as words: the key, the button or `release`.
    fn input(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.folder.join("input")).unwrap_or_default();
        text.lines()
            .map(|line| {
                let value: Value = serde_json::from_str(line).unwrap_or_default();
                value["code"].as_str().or(value["button"].as_str()).unwrap_or("release").to_owned()
            })
            .collect()
    }

    fn ended(&self) -> Option<String> {
        self.events.lock().unwrap().iter().find_map(|event| match event {
            Event::Session { state, reason, .. } if state == "ended" => Some(reason.clone()),
            _ => None,
        })
    }

    fn routes(&self) -> Vec<String> {
        let word = |v: &Value| v["route"].as_str().or(v["state"].as_str()).unwrap_or_default().to_owned();
        self.all("rtc.state").iter().map(word).collect()
    }

    /// Moves a moment of the session into the past.
    fn ago(&mut self, seconds: u64, moment: impl FnOnce(&mut Paths) -> &mut Instant) {
        let moment = moment(self.core.sessions.get_mut(&self.id).unwrap().paths.as_mut().unwrap());
        *moment = Instant::now().checked_sub(Duration::from_secs(seconds)).expect("the clock runs for longer");
    }
}

fn word(path: &str, m: u64) -> String {
    json!({"t": "path", "to": path, "m": m}).to_string()
}

fn text(data: &[u8]) -> Value {
    serde_json::from_slice(data).unwrap()
}

const MOMENT: Duration = Duration::from_millis(200);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_does_not_say_the_word_gets_webrtc_only() {
    for hello in [json!({}), json!({"tunnel": 0}), json!({"tunnel": "1"})] {
        let mut bench = Bench::new(ALL, None).await;
        bench.hello(hello).await;
        bench.run(MOMENT).await;
        assert_eq!((bench.all("rtc.offer").len(), bench.all("tunnel.offer").len()), (1, 0));
        assert!(!bench.server.dialled(MOMENT).await);
        // And all goes as it always did.
        bench.rtc_is(PeerConnectionState::Connected).await;
        bench.rtc_says(CLICK).await;
        bench.rtc_is(PeerConnectionState::Disconnected).await;
        bench.rtc_is(PeerConnectionState::Connected).await;
        let mut input = bench.input();
        input.dedup();
        assert_eq!(input, ["left", "release"]);
        assert_eq!(bench.routes(), ["direct", "reconnecting", "direct"]);
        bench.rtc_is(PeerConnectionState::Failed).await;
        assert_eq!(bench.ended().as_deref(), Some("connection_lost"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_tunnel_is_offered_first_and_carries_picture_and_input() {
    let mut bench = Bench::new(ALL, None).await;
    bench.hello(json!({"tunnel": 1})).await;
    let (answer, mut line) = bench.offered(1).await;
    let kinds: Vec<_> = bench.told.iter().map(|t| t.0.as_str()).filter(|k| k.ends_with(".offer")).collect();
    assert_eq!(kinds, ["tunnel.offer", "rtc.offer"]);
    bench.answer(&answer).await;
    let (kind, data) = line.next().await.unwrap();
    assert_eq!((kind, text(&data)), (CONTROL, json!({"t": "can", "clipboard": true, "files": true})));
    // Nothing more before the page's first word, and nothing it says before that counts.
    line.control(&key("KeyA")).await;
    line.message(CLIPBOARD, br#"{"t":"set","text":"early"}"#).await;
    line.message(FILE_TEXT, br#"{"t":"offer","id":1,"name":"a.txt","size":1}"#).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(CONTROL).await)["t"], "read");
    assert!(line.end.quiet(MOMENT).await);
    assert_eq!((bench.live().state, bench.input().len()), ("connecting", 0));
    assert!(!bench.folder.join("clipboard").exists() && !bench.folder.join("received").exists());
    assert!(bench.live().capture.is_none(), "nothing is captured yet");

    line.control(&word("tunnel", 1)).await;
    bench.until("the connection", |b| b.live().state == "connected").await;
    let (n, whole, _) = line.picture().await;
    assert_eq!((n, whole), (1, true));
    line.control(&key("KeyB")).await;
    line.control(r#"{"t":"displays"}"#).await;
    bench.until("the key", |b| b.input().contains(&"KeyB".into())).await;
    assert_eq!(text(&line.hears(CONTROL).await), json!({"t": "displays", "displays": [], "current": ""}));
    assert!(!bench.input().contains(&"KeyA".into()));
    assert_eq!(bench.routes(), ["server"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_false_answer_ends_the_session_and_nothing_left_the_computer() {
    for lie in ["signature", "n", "key"] {
        let mut bench = Bench::new(ALL, None).await;
        bench.hello(json!({"tunnel": 1})).await;
        let (mut answer, mut line) = bench.offered(1).await;
        line.control(&word("tunnel", 1)).await;
        line.control(CLICK).await;
        match lie {
            "signature" => answer.binding.signature = Page::new().key.sign(b"something else"),
            "n" => answer.n = 2,
            _ => {
                answer.key =
                    bench.page.answer(&bench.offer().unwrap(), &bench.grant, &bench.core.key.as_ref().unwrap().public_key(), 0).0.key
            }
        }
        bench.answer(&answer).await;
        bench.run(MOMENT).await;
        assert_eq!(bench.ended().as_deref(), Some("peer_unverified"), "{lie}");
        assert_eq!(line.end.raw().await, None, "{lie}");
        assert!(bench.input().is_empty(), "{lie}");
        assert_eq!(bench.all("session.end"), [json!({"detail": "peer_unverified"})]);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_not_granted_does_nothing_on_the_tunnel() {
    let mut bench = Bench::new(&["view"], None).await;
    std::fs::write(bench.folder.join("clipboard"), "secret").unwrap();
    bench.hello(json!({"tunnel": 1})).await;
    let (answer, mut line) = bench.offered(1).await;
    bench.answer(&answer).await;
    assert_eq!(text(&line.hears(CONTROL).await), json!({"t": "can", "clipboard": false, "files": false}));
    line.control(&word("rtc", 1)).await; // no pictures in between
    line.control(&word("tunnel", 2)).await;
    line.control(CLICK).await;
    line.message(CLIPBOARD, br#"{"t":"get"}"#).await;
    line.message(CLIPBOARD, br#"{"t":"set","text":"x"}"#).await;
    line.message(FILE_TEXT, br#"{"t":"offer","id":1,"name":"a.txt","size":1}"#).await;
    line.message(FILE_TEXT, br#"{"t":"list","id":2,"path":""}"#).await;
    bench.run(Duration::from_millis(500)).await;
    while let Ok(Some((kind, data))) = tokio::time::timeout(MOMENT, line.next()).await {
        // Beside pictures only what needs no right: the screens, and how much was read.
        assert!(kind == PICTURE || (kind == CONTROL && ["displays", "read"].contains(&text(&data)["t"].as_str().unwrap())));
    }
    assert!(!bench.input().contains(&"left".into()));
    assert_eq!(std::fs::read_to_string(bench.folder.join("clipboard")).unwrap(), "secret");
    assert!(!bench.folder.join("received").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_cut_a_new_tunnel_with_new_keys_goes_on() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    let first = bench.offer().unwrap();
    let host_key = bench.core.key.as_ref().unwrap().public_key();
    let (old, _) = bench.page.answer(&first, &bench.grant, &host_key, 0);
    line.control(CLICK).await;
    bench.until("the click", |b| b.input().last().is_some_and(|last| last == "left")).await;
    line.end.close(4001).await;
    bench.until("the cut", |b| b.live().state == "reconnecting").await;
    assert_eq!(bench.input().last().unwrap(), "release");

    let (answer, mut line) = bench.offered(2).await;
    assert_ne!(bench.offer().unwrap().key, first.key);
    // The answer to the first one again, or late: it opens nothing, and ends nothing.
    bench.answer(&old).await;
    bench.run(MOMENT).await;
    assert!(line.end.quiet(MOMENT).await && bench.ended().is_none());
    bench.answer(&answer).await;
    line.control(&word("tunnel", 1)).await;
    line.control(&key("KeyB")).await;
    bench.until("the key", |b| b.input().last().is_some_and(|last| last == "KeyB")).await;
    let (n, whole, _) = line.picture().await;
    assert_eq!((n, whole), (1, true), "numbers begin again");
    // So short a break is not told. What is told in the end is true.
    assert_eq!(bench.routes(), ["server"]);
    // Nor does the same answer count twice.
    bench.answer(&answer).await;
    bench.run(MOMENT).await;
    assert!(bench.ended().is_none() && bench.paths().unwrap().up);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_session_goes_on_over_the_path_that_is_left() {
    let (mut bench, line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Failed).await;
    assert_eq!((bench.live().state, bench.ended()), ("connected", None));
    assert!(bench.live().rtc.is_none());
    line.end.close(4001).await;
    bench.until("the cut", |b| b.live().state == "reconnecting").await;
    // Not at once: the tunnel may come back.
    bench.core.tick();
    assert_eq!(bench.ended(), None);
    let long_ago = Instant::now().checked_sub(Duration::from_secs(31)).unwrap();
    bench.core.sessions.get_mut(&bench.id).unwrap().paths.as_mut().unwrap().pathless = Some(long_ago);
    bench.core.tick();
    assert_eq!(bench.ended().as_deref(), Some("connection_lost"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_webrtc_the_tunnel_lies_idle_and_comes_back_at_once() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    let mut last = 0;
    for _ in 0..3 {
        last = line.picture().await.0;
        line.control(&json!({"t": "ack", "n": last}).to_string()).await;
        bench.run(Duration::from_millis(30)).await;
    }
    bench.rtc_is(PeerConnectionState::Connected).await;
    let takers = bench.live().capture.as_ref().unwrap().takers.clone();
    assert_eq!(takers.who(), [true, true], "both, so that the page sees WebRTC work");
    bench.rtc_says(&word("rtc", 2)).await;
    line.control(&word("rtc", 2)).await;
    bench.run(MOMENT).await;
    assert_eq!(takers.who(), [false, true]);
    let moved = Instant::now();
    while let Ok(Some((kind, data))) = tokio::time::timeout(Duration::from_millis(600), line.next()).await {
        assert!(moved.elapsed() < Duration::from_secs(1), "the encoder goes on");
        if kind == PICTURE && data[0] & 1 == 1 {
            last += 1;
        }
    }
    // WebRTC breaks, and the page moves back.
    bench.rtc_is(PeerConnectionState::Disconnected).await;
    assert_eq!(bench.live().state, "connected", "the tunnel is still there");
    let broke = Instant::now();
    line.control(&word("tunnel", 3)).await;
    bench.run(Duration::from_millis(50)).await;
    let (n, whole, _) = line.picture().await;
    assert!(broke.elapsed() < Duration::from_secs(1), "black for {:?}", broke.elapsed());
    assert_eq!((n, whole), (last + 1, true));
    assert_eq!(takers.who(), [true, false]);
    bench.run(Duration::from_secs(1)).await;
    bench.core.tick();
    bench.run(MOMENT).await;
    assert_eq!(bench.routes().last().unwrap(), "server");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_tunnel_while_webrtc_is_used_is_nothing_to_notice() {
    let (mut bench, line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    bench.rtc_says(CLICK).await;
    line.end.close(4001).await;
    let mut line = bench.tunnel(2, "rtc", 2).await;
    assert_eq!(bench.input().last().unwrap(), "left", "what is held on WebRTC stays held");
    bench.run(MOMENT).await;
    assert_eq!(bench.live().state, "connected");
    assert!(!bench.routes().contains(&"reconnecting".into()));
    assert_eq!(line.next().await.unwrap().0, CONTROL);
    assert!(line.end.quiet(MOMENT).await, "no pictures for WebRTC");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn input_counts_only_on_the_path_of_the_newest_move() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    let start = bench.input().len();
    bench.rtc_says(&key("Digit1")).await; // before any move there
    bench.rtc_says(&word("rtc", 2)).await;
    bench.rtc_says(&key("KeyA")).await; // the first one after a move is not lost
    line.control(&key("Digit2")).await; // sent before the move, or by nobody honest
    bench.run(MOMENT).await;
    line.control(&word("rtc", 2)).await; // the same move again
    bench.run(MOMENT).await;
    line.control(&word("tunnel", 3)).await;
    bench.run(MOMENT).await;
    bench.rtc_says(&key("Digit3")).await; // stuck on WebRTC
    bench.rtc_says(&word("rtc", 2)).await; // an old move
    bench.rtc_says(&key("Digit4")).await;
    line.control(&key("KeyB")).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.input()[start..], ["release", "KeyA", "release", "KeyB"]);
    bench.rtc_says(&word("rtc", 4)).await;
    bench.rtc_says(&key("KeyC")).await;
    assert_eq!(bench.input().last().unwrap(), "KeyC");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_clipboard_goes_through_the_tunnel_with_the_same_limits() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    let long = "a".repeat(60_000);
    line.message(CLIPBOARD, json!({"t": "set", "text": long}).to_string().as_bytes()).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(CLIPBOARD).await), json!({"t": "ok", "bytes": 60_000}));
    assert_eq!(std::fs::read_to_string(bench.folder.join("clipboard")).unwrap(), long);
    line.message(CLIPBOARD, br#"{"t":"get"}"#).await;
    bench.run(Duration::from_millis(50)).await;
    assert_eq!(text(&line.hears(CLIPBOARD).await), json!({"t": "error", "code": "busy"}), "two a second at most");
    tokio::time::sleep(Duration::from_millis(500)).await;
    line.message(CLIPBOARD, br#"{"t":"get"}"#).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(CLIPBOARD).await), json!({"t": "text", "text": long}));
    assert_eq!(bench.all("session.activity").len(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clipboard_message_that_overtakes_the_move_waits_a_second() {
    let (mut bench, _line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    let set = |text: &str| RtcEvent::Clipboard(json!({"t": "set", "text": text}).to_string().into_bytes());
    let there = |bench: &Bench| std::fs::read_to_string(bench.folder.join("clipboard")).unwrap_or_default();
    bench.rtc(set("one")).await;
    assert_eq!(there(&bench), "");
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(there(&bench), "one");
    bench.rtc_says(&word("tunnel", 3)).await; // not said there by an honest page
    assert_eq!(bench.paths().unwrap().moves.path, Path::Rtc);

    let (mut bench, _line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc(set("late")).await;
    bench.run(Duration::from_millis(1200)).await;
    assert!(bench.paths().unwrap().held.is_none());
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(there(&bench), "", "after a second it counts no more");
}

/// Sends a file of these bytes, as the page does, up to the answer.
async fn send(bench: &mut Bench, line: &mut Line, id: u32, name: &str, size: usize) -> Value {
    line.message(FILE_TEXT, json!({"t": "offer", "id": id, "name": name, "size": size}).to_string().as_bytes()).await;
    bench.run(MOMENT).await;
    text(&line.hears(FILE_TEXT).await)
}

async fn bytes(line: &mut Line, id: u32, seq: u32, data: &[u8]) {
    line.message(FILE_BYTES, &[&id.to_be_bytes()[..], &seq.to_be_bytes(), data].concat()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_go_through_the_tunnel_and_fail_when_it_is_cut() {
    use sha2::Digest as _;
    let (mut bench, mut line) = Bench::running(ALL).await;
    let data = vec![7u8; 40_000];
    assert_eq!(send(&mut bench, &mut line, 1, "a.txt", data.len()).await["t"], "accept");
    bytes(&mut line, 1, 0, &data[..32_768]).await;
    bytes(&mut line, 1, 1, &data[32_768..]).await;
    let sum = hex::encode(sha2::Sha256::digest(&data));
    line.message(FILE_TEXT, json!({"t": "done", "id": 1, "sha256": sum}).to_string().as_bytes()).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(FILE_TEXT).await), json!({"t": "saved", "id": 1}));
    assert_eq!(std::fs::read(bench.folder.join("received/a.txt")).unwrap(), data);

    assert_eq!(send(&mut bench, &mut line, 2, "b.txt", data.len()).await["t"], "accept");
    bytes(&mut line, 2, 0, &data[..100]).await;
    bench.run(MOMENT).await;
    let files = |bench: &Bench| std::fs::read_dir(bench.folder.join("received")).unwrap().count();
    assert_eq!(files(&bench), 2);
    line.end.close(4001).await;
    let mut line = bench.tunnel(2, "tunnel", 1).await;
    assert_eq!(files(&bench), 1, "what was not complete is gone");
    let failed = |e: &Event| matches!(e, Event::File { state, error, .. } if state == "failed" && error == "connection");
    assert_eq!(bench.events.lock().unwrap().iter().filter(|e| failed(e)).count(), 1);
    // The next one goes on over the new tunnel, and the session's limits count on.
    assert_eq!(send(&mut bench, &mut line, 2, "c.txt", 5).await["t"], "accept");
    assert!(bench.live().files.as_ref().unwrap().counted() >= (80_005, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_stay_on_the_way_of_the_first_message_until_the_page_chooses_again() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    assert_eq!(send(&mut bench, &mut line, 1, "a.txt", 10).await["t"], "accept");
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    // The picture moved, the file did not.
    bytes(&mut line, 1, 0, &[1; 5]).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.live().files_way, Some(Way::Tunnel(1)));
    // The page saw the tunnel break before this computer did, and took WebRTC for the next one.
    bench.rtc(RtcEvent::Files(br#"{"t":"offer","id":2,"name":"b.txt","size":3}"#.to_vec(), false)).await;
    assert_eq!(bench.live().files_way, Some(Way::Rtc));
    // The rest of the old one does nothing any more.
    bytes(&mut line, 1, 1, &[1; 5]).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.live().files_way, Some(Way::Rtc));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_that_are_turned_off_are_refused_on_the_tunnel_too() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    bench.core.command(Command::SetFiles { enabled: false }).await;
    line.message(FILE_TEXT, br#"{"t":"offer","id":1,"name":"a.txt","size":1}"#).await;
    bench.run(MOMENT).await;
    assert!(!bench.folder.join("received").exists());
    line.end.close(4001).await;
    let mut line = bench.tunnel(2, "tunnel", 1).await;
    assert_eq!(text(&line.hears(CONTROL).await), json!({"t": "can", "clipboard": true, "files": false}));
    // Turned on again, this tunnel has no files all the same, as WebRTC without its channel.
    bench.core.command(Command::SetFiles { enabled: true }).await;
    line.message(FILE_TEXT, br#"{"t":"offer","id":1,"name":"a.txt","size":1}"#).await;
    bench.run(MOMENT).await;
    assert!(!bench.folder.join("received").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whatever_ends_the_session_ends_the_tunnel_with_it() {
    for how in ["stop", "revoked", "lease", "enrollment"] {
        let (mut bench, mut line) = Bench::running(ALL).await;
        line.control(CLICK).await;
        bench.until("the click", |b| b.input().last().is_some_and(|last| last == "left")).await;
        let takers = bench.live().capture.as_ref().unwrap().takers.clone();
        match how {
            "stop" => bench.core.command(Command::End { session_id: bench.id }).await,
            "revoked" => bench.signal("session.revoked", json!({"reason": "device_revoked"})).await,
            "lease" => {
                bench.core.sessions.get_mut(&bench.id).unwrap().lease_until = Instant::now();
                bench.core.tick();
            }
            _ => bench.core.forget_enrollment().unwrap(),
        }
        assert!(bench.ended().is_some(), "{how}");
        assert_eq!(bench.input().last().unwrap(), "release", "{how}");
        assert!(!takers.any(), "{how}: nobody takes pictures any more");
        soon("the end of the connection", async { while line.next().await.is_some() {} }).await;
        // What was said about it in the meantime comes too late for the server. That is no news for the app.
        bench.signal("error", json!({"code": "INVALID_STATE", "message": "This session has ended."})).await;
        assert!(!bench.events.lock().unwrap().iter().any(|e| matches!(e, Event::Error { code, .. } if code == "INVALID_STATE")), "{how}");
        // And no other one is offered.
        bench.core.tick();
        bench.run(MOMENT).await;
        assert_eq!(bench.all("tunnel.offer").len(), 1, "{how}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_without_the_tunnel_is_dialled_once() {
    let mut bench = Bench::new(ALL, Some(200)).await;
    bench.hello(json!({"tunnel": 1})).await;
    bench.until("the refusal", |b| b.paths().is_some_and(|p| p.never)).await;
    bench.ago(60, |p| &mut p.offered);
    bench.core.tick();
    bench.run(MOMENT).await;
    assert_eq!(bench.all("tunnel.offer").len(), 1);
    // WebRTC carries it, and its end is the session's.
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    bench.rtc_says(CLICK).await;
    assert_eq!((bench.live().state, bench.input().last().unwrap().as_str()), ("connected", "left"));
    bench.rtc_is(PeerConnectionState::Failed).await;
    assert_eq!(bench.ended().as_deref(), Some("connection_lost"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_end_that_waits_alone_offers_again_more_and_more_rarely() {
    let mut bench = Bench::new(ALL, None).await;
    bench.hello(json!({"tunnel": 1})).await;
    let mut waits = Vec::new();
    for n in 1..=5 {
        bench.offered(n).await;
        bench.core.tick();
        assert_eq!(bench.paths().unwrap().n, n, "it has 10 seconds");
        bench.ago(10, |p| &mut p.offered);
        bench.core.tick();
        if bench.paths().unwrap().n == n {
            let next = bench.paths().unwrap().next.expect("another one follows");
            waits.push(next.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000));
            bench.ago(0, |p| p.next.as_mut().unwrap());
            // Not while the server is away: it could not be told.
            let token = bench.core.device_token.take();
            bench.core.tick();
            assert_eq!(bench.paths().unwrap().n, n);
            bench.core.device_token = token;
            bench.core.tick();
        } else {
            waits.push(0);
        }
    }
    assert_eq!(waits, [0, 1, 2, 5, 5]);
}

#[test]
fn an_old_move_changes_nothing() {
    let mut moves = Moves::default();
    assert!(!moves.applies(Way::Rtc) && !moves.applies(Way::Tunnel(1)), "before the first word");
    assert!(!moves.heard(Way::Tunnel(1), Path::Tunnel, 1), "every session begins there");
    assert!(moves.applies(Way::Tunnel(1)) && !moves.applies(Way::Rtc));
    assert!(moves.heard(Way::Tunnel(1), Path::Rtc, 2), "it can come on the tunnel first");
    assert!(!moves.applies(Way::Rtc) && !moves.applies(Way::Tunnel(1)));
    assert!(!moves.heard(Way::Rtc, Path::Rtc, 2));
    assert!(moves.applies(Way::Rtc));
    assert!(!moves.heard(Way::Tunnel(1), Path::Tunnel, 2), "one number is one move");
    assert!(!moves.heard(Way::Tunnel(1), Path::Tunnel, 1) && moves.applies(Way::Rtc));
    assert!(!moves.heard(Way::Rtc, Path::Tunnel, 3), "only the tunnel says that");
    assert!(moves.heard(Way::Tunnel(2), Path::Tunnel, 3));
    assert!(moves.applies(Way::Tunnel(2)) && !moves.applies(Way::Rtc));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_screens_are_told_as_soon_as_the_capture_has_begun() {
    // The page asked before the screens were known, or does not ask at all.
    let (mut bench, mut line) = Bench::running(ALL).await;
    let told = async { while text(&line.hears(CONTROL).await)["t"] != "displays" {} };
    let told = tokio::time::timeout(Duration::from_secs(2), told);
    let run = async { bench.run(Duration::from_secs(2)).await };
    assert!(tokio::join!(told, run).0.is_ok(), "no displays came");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_does_not_stay_down_on_a_line_that_went_away_without_a_word() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    let ticks = async |bench: &mut Bench, seconds: u32| {
        for _ in 0..seconds {
            bench.run(Duration::from_secs(1)).await;
            bench.core.tick();
        }
    };
    line.control(&key("Backspace")).await;
    for _ in 0..6 {
        line.control(r#"{"t":"held"}"#).await;
        ticks(&mut bench, 1).await;
    }
    assert_eq!(bench.input().last().unwrap(), "Backspace", "the page says that it is still held");
    ticks(&mut bench, 2).await;
    assert_eq!(bench.input().last().unwrap(), "Backspace", "that can be a slow line");
    ticks(&mut bench, 3).await;
    assert_eq!(bench.input().last().unwrap(), "release");
    // Once, and without giving the tunnel up.
    ticks(&mut bench, 2).await;
    assert_eq!(bench.input().iter().filter(|word| *word == "release").count(), 1);
    assert!(bench.paths().unwrap().up);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_went_up_again_is_not_let_go_after_a_quiet_time() {
    if let Some(log) = log_of("what_went_up_again_is_not_let_go_after_a_quiet_time") {
        assert_eq!(log.matches("held down").count(), 1, "for the key that was: {log}");
        return;
    }
    let (mut bench, mut line) = Bench::running(ALL).await;
    for down in [true, false] {
        line.control(&json!({"t": "key", "code": "KeyA", "down": down}).to_string()).await;
        line.control(&json!({"t": "button", "button": "left", "down": down, "x": 0.5, "y": 0.5}).to_string()).await;
    }
    for _ in 0..6 {
        bench.run(Duration::from_secs(1)).await;
        bench.core.tick();
    }
    assert_eq!(bench.input(), ["KeyA", "left", "KeyA", "left"], "nothing was held");
    // One of two goes up: the other is still down.
    line.control(&key("KeyB")).await;
    line.control(&key("KeyC")).await;
    line.control(r#"{"t":"key","code":"KeyC","down":false}"#).await;
    for _ in 0..6 {
        bench.run(Duration::from_secs(1)).await;
        bench.core.tick();
    }
    assert_eq!(bench.input().last().unwrap(), "release");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moves_at_the_pace_that_is_allowed_do_not_fill_the_log() {
    if let Some(log) = log_of("moves_at_the_pace_that_is_allowed_do_not_fill_the_log") {
        let lines = log.lines().filter(|line| line.contains("the page uses")).count();
        assert_eq!(lines, 51, "50, and one that says that it is the last");
        return;
    }
    let (mut bench, _line) = Bench::running(&["view"]).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    for m in 2..200 {
        // As if the time for one more move had passed on both ways.
        let paths = bench.core.sessions.get_mut(&bench.id).unwrap().paths.as_mut().unwrap();
        (paths.rtc_moves, paths.tunnel_moves) = (Allowance::new(MOVES), Allowance::new(MOVES));
        let (way, to) = if m % 2 == 0 { (Way::Rtc, "rtc") } else { (Way::Tunnel(1), "tunnel") };
        bench.core.on_path(bench.id, way, RtcEvent::Message(word(to, m).into_bytes()), None).await;
    }
    assert!(bench.ended().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_are_told_one_by_one_and_many_at_once_as_a_sum() {
    let (mut bench, mut line) = Bench::running(&["view", "files"]).await;
    let sum = |bench: &Bench| bench.all("session.activity").iter().map(|a| a["bytes"].as_u64().unwrap()).sum::<u64>();
    let files = |bench: &Bench| bench.all("session.activity").iter().map(|a| a["files"].as_u64().unwrap_or(1)).sum::<u64>();
    let done = |bench: &Bench| {
        let done = |e: &&Event| matches!(e, Event::File { state, .. } if state == "done");
        bench.events.lock().unwrap().iter().filter(done).count()
    };
    let send = async |bench: &mut Bench, line: &mut Line, ids: std::ops::Range<u32>| {
        for id in ids {
            // The hash of a file with one byte.
            let hash = "6e340b9cffb37a989ca544e6bb780a2c78901d3fb33738768511a30617afa01d";
            line.message(FILE_TEXT, json!({"t": "offer", "id": id, "name": format!("{id}.txt"), "size": 1}).to_string().as_bytes()).await;
            bytes(line, id, 0, &[0]).await;
            line.message(FILE_TEXT, json!({"t": "done", "id": id, "sha256": hash}).to_string().as_bytes()).await;
            bench.until("the file", |b| done(b) as u32 == id).await;
        }
    };
    let began = Instant::now();
    send(&mut bench, &mut line, 1..301).await;
    bench.core.tick();
    bench.run(MOMENT).await;
    assert_eq!((sum(&bench), files(&bench)), (300, 300));
    // The first ones each, then 5 a second and a sum a second.
    let words = bench.all("session.activity");
    let most = 21 + 6 * (1 + began.elapsed().as_secs() as usize);
    assert!(words.len() <= most, "{} words", words.len());
    assert!(words[..20].iter().all(|word| *word == json!({"kind": "file_to_host", "bytes": 1})), "{words:?}");
    // The last sum does not wait for the next second.
    send(&mut bench, &mut line, 301..304).await;
    bench.core.command(Command::End { session_id: bench.id }).await;
    bench.run(MOMENT).await;
    assert_eq!((sum(&bench), files(&bench)), (303, 303));
    let place = |kind: &str| bench.told.iter().rposition(|(k, _)| k == kind).unwrap();
    assert!(place("session.activity") < place("session.end"));
}

/// What the program writes to its log while the test `name` runs in a process of its own. None inside that process.
fn log_of(name: &str) -> Option<String> {
    const INSIDE: &str = "REMVANTA_TEST_LOG_OF";
    if std::env::var_os(INSIDE).is_some() {
        return None;
    }
    let args = [&format!("runtime::paths::tests::{name}"), "--exact", "--nocapture"];
    let run = std::process::Command::new(std::env::current_exe().unwrap()).args(args).env(INSIDE, "1").output().unwrap();
    let log = String::from_utf8_lossy(&run.stderr).into_owned();
    assert!(String::from_utf8_lossy(&run.stdout).contains("1 passed"), "{log}");
    Some(log)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn endless_moves_do_not_reach_the_server_or_the_log() {
    if let Some(log) = log_of("endless_moves_do_not_reach_the_server_or_the_log") {
        let lines = log.lines().filter(|line| line.starts_with("remvanta: ")).count();
        assert!(lines < 60, "{lines} lines");
        return;
    }
    let (mut bench, line) = Bench::running(&["view"]).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    // On WebRTC they are left out, whether they change the path or not.
    let began = Instant::now();
    for m in 2..2_000 {
        bench.core.rtc(bench.id, Way::Rtc, RtcEvent::Message(word("rtc", m).into_bytes())).await;
    }
    bench.run(MOMENT).await;
    assert!(bench.ended().is_none() && bench.paths().unwrap().up);
    assert!(bench.all("rtc.state").len() <= 3, "{} words to the server", bench.all("rtc.state").len());
    // On the tunnel they end it.
    let mut line = line;
    for m in 0..2_000u64 {
        let frame = line.keys.send.seal(CONTROL, word(if m % 2 == 0 { "tunnel" } else { "rtc" }, 10_000 + m).as_bytes()).unwrap();
        line.end.try_raw(tokio_tungstenite::tungstenite::Message::binary(frame)).await;
    }
    bench.until("the end of the tunnel", |b| b.paths().unwrap().n == 2).await;
    bench.run(Duration::from_secs(2)).await;
    let most = 4 + began.elapsed().as_secs() as usize;
    let said = bench.all("rtc.state").len();
    let events = bench.events.lock().unwrap().iter().filter(|e| matches!(e, Event::Session { .. })).count();
    assert!(said <= most && events <= most + 2, "{said} words to the server and {events} events in {:?}", began.elapsed());
    assert!(bench.ended().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quick_move_there_and_back_ends_with_the_true_route() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    for (path, m) in [("rtc", 2), ("tunnel", 3), ("rtc", 4)] {
        if path == "rtc" {
            bench.rtc_says(&word(path, m)).await;
        }
        line.control(&word(path, m)).await;
        bench.run(Duration::from_millis(50)).await;
    }
    for _ in 0..2 {
        bench.run(Duration::from_millis(1_050)).await;
        bench.core.tick();
    }
    bench.run(MOMENT).await;
    assert_eq!(bench.routes().last().unwrap(), "direct");
    assert_eq!(bench.live().route, "direct");
    assert!(bench.routes().len() <= 3, "{:?}", bench.routes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_word_that_names_the_path_in_use_changes_nothing() {
    let (mut bench, mut line) = Bench::running(ALL).await;
    line.control(CLICK).await;
    line.control(&word("tunnel", 2)).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.input(), ["left"], "nothing is let go");
    // But its number counts.
    line.control(&word("rtc", 1)).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.paths().unwrap().moves.path, Path::Tunnel);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn input_from_a_webrtc_that_is_down_does_not_count() {
    let (mut bench, _line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    bench.rtc_says(&key("KeyA")).await;
    bench.rtc_is(PeerConnectionState::Disconnected).await;
    let before = bench.input();
    assert_eq!(before.last().unwrap(), "release");
    bench.rtc_says(&key("KeyB")).await;
    let set = RtcEvent::Clipboard(br#"{"t":"set","text":"x"}"#.to_vec());
    bench.rtc(set).await;
    assert_eq!(bench.input(), before);
    assert!(!bench.folder.join("clipboard").exists());
    // Back within a second: what waited counts, and so does what comes now.
    bench.rtc_is(PeerConnectionState::Connected).await;
    assert_eq!(std::fs::read_to_string(bench.folder.join("clipboard")).unwrap(), "x");
    bench.rtc_says(&key("KeyC")).await;
    assert_eq!(bench.input().last().unwrap(), "KeyC");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn with_no_path_left_nothing_is_held_and_nothing_captured() {
    let (mut bench, line) = Bench::running(ALL).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    let takers = bench.live().capture.as_ref().unwrap().takers.clone();
    line.end.close(4001).await;
    bench.until("the cut", |b| !b.paths().unwrap().up).await;
    assert_eq!(takers.who(), [false, true]);
    bench.rtc_is(PeerConnectionState::Disconnected).await;
    assert_eq!((bench.live().state, takers.who()), ("reconnecting", [false, false]));
    assert_eq!(bench.input().last().unwrap(), "release");
    bench.rtc_is(PeerConnectionState::Connected).await;
    assert_eq!(takers.who(), [false, true]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_does_not_give_the_disk_a_new_limit() {
    let mut bench = Bench::new(&["view", "control", "files", "browse"], None).await;
    bench.core.config.files_worker = Some(crate::worker::Worker(Arc::new(crate::worker::Inside)));
    bench.hello(json!({"tunnel": 1})).await;
    let mut line = bench.tunnel(1, "tunnel", 1).await;
    let make =
        |id: u32, bench: &Bench| json!({"t": "make", "id": id, "path": bench.folder.to_str(), "name": "folder"}).to_string().into_bytes();
    line.message(FILE_TEXT, &make(1, &bench)).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(FILE_TEXT).await)["t"], "made");
    assert_eq!(bench.live().counts.all(), (0, 1, 0));
    bench.live().counts.raise(0, 9_999, 0);
    line.end.close(4001).await;
    let mut line = bench.tunnel(2, "tunnel", 1).await;
    line.message(FILE_TEXT, &make(2, &bench)).await;
    bench.run(MOMENT).await;
    assert_eq!(text(&line.hears(FILE_TEXT).await), json!({"t": "refused", "id": 2, "code": "session_limit"}));
}

const HEARS: &[&str] = &["view", "audio"];
const SOUND_PLEASE: &str = r#"{"t":"sound"}"#;

impl Bench {
    /// A session with a computer that has a sound to give: a test tone.
    async fn with_tone(capabilities: &[&str]) -> (Bench, Line) {
        let mut bench = Bench::new(capabilities, None).await;
        bench.core.config.audio = AudioMode::Tone;
        bench.hello(json!({"tunnel": 1})).await;
        let line = bench.tunnel(1, "tunnel", 1).await;
        (bench, line)
    }

    fn recorded_for(&self) -> Option<Way> {
        self.core.sessions.get(&self.id)?.sound.as_ref().map(|(way, _)| *way)
    }

    async fn say(&mut self, line: &mut Line, message: &str) {
        line.control(message).await;
        self.run(MOMENT).await;
    }
}

/// The numbers of the packets of sound that come in this time.
async fn sound(line: &mut Line, time: Duration) -> Vec<u32> {
    let (mut numbers, end) = (Vec::new(), tokio::time::Instant::now() + time);
    while let Ok(Some((kind, data))) = tokio::time::timeout_at(end, line.next()).await {
        if kind == SOUND {
            numbers.push(u32::from_be_bytes(data[..4].try_into().unwrap()));
        }
    }
    numbers
}

/// Passes over what was under way.
async fn passed(line: &mut Line) {
    sound(line, MOMENT).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sound_goes_to_a_page_that_asks_and_stops_at_its_word() {
    let (mut bench, mut line) = Bench::with_tone(HEARS).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.recorded_for(), None, "nobody asked");
    assert_eq!(sound(&mut line, MOMENT).await, [0u32; 0]);
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(1)));
    let numbers = sound(&mut line, 3 * MOMENT).await;
    assert_eq!(numbers[..10], (1..=10).collect::<Vec<_>>());
    bench.say(&mut line, r#"{"t":"nosound"}"#).await;
    assert_eq!(bench.recorded_for(), None);
    passed(&mut line).await;
    // For the rest of the session, on every path.
    bench.say(&mut line, SOUND_PLEASE).await;
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(bench.recorded_for(), None);
    assert_eq!(sound(&mut line, MOMENT).await, [0u32; 0]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nothing_is_recorded_without_the_grant_or_where_it_is_off() {
    let (mut bench, mut line) = Bench::with_tone(ALL).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), None, "not granted");
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(bench.recorded_for(), None, "nor on WebRTC");

    let (mut bench, mut line) = Bench::running(HEARS).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), None, "this computer does not offer its sound");

    // Before the page named its path nothing counts.
    let mut bench = Bench::new(HEARS, None).await;
    bench.core.config.audio = AudioMode::Tone;
    bench.hello(json!({"tunnel": 1})).await;
    let (answer, mut line) = bench.offered(1).await;
    bench.answer(&answer).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    line.control(&word("tunnel", 1)).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.recorded_for(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_sound_follows_the_path_and_every_tunnel_is_asked_anew() {
    let (mut bench, mut line) = Bench::with_tone(HEARS).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    let before = *sound(&mut line, MOMENT).await.last().unwrap();
    bench.rtc_is(PeerConnectionState::Connected).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(1)), "the page has not moved yet");
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(bench.recorded_for(), Some(Way::Rtc));
    passed(&mut line).await;
    assert_eq!(sound(&mut line, 2 * MOMENT).await, [0u32; 0], "it is never sent twice");
    // An interrupted WebRTC gets nothing.
    bench.rtc_is(PeerConnectionState::Disconnected).await;
    assert_eq!(bench.recorded_for(), None);
    // Back on the tunnel the page gets ready first, and asks then.
    bench.say(&mut line, &word("tunnel", 3)).await;
    assert_eq!(bench.recorded_for(), None, "not asked since the move");
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(1)));
    let after = sound(&mut line, MOMENT).await;
    assert!(after[0] > before + 20, "a number is a place in time: {before}, then {after:?}");

    line.end.close(4001).await;
    bench.until("the cut", |b| b.recorded_for().is_none()).await;
    let mut line = bench.tunnel(2, "tunnel", 3).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.recorded_for(), None, "this tunnel was not asked");
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(2)));
    assert_eq!(sound(&mut line, MOMENT).await[0], 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_cannot_play_the_sound_after_all_ends_the_recording_for_this_tunnel() {
    let (mut bench, mut line) = Bench::with_tone(HEARS).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(1)));
    bench.say(&mut line, r#"{"t":"soundless"}"#).await;
    assert_eq!(bench.recorded_for(), None);
    passed(&mut line).await;
    // It cannot be turned on and off without an end.
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), None);
    assert_eq!(sound(&mut line, MOMENT).await, [0u32; 0]);
    // WebRTC has a sound of its own, and the next tunnel is another try.
    bench.rtc_is(PeerConnectionState::Connected).await;
    bench.rtc_says(&word("rtc", 2)).await;
    assert_eq!(bench.recorded_for(), Some(Way::Rtc));
    bench.say(&mut line, &word("tunnel", 3)).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), None, "still the same tunnel");
    line.end.close(4001).await;
    let mut line = bench.tunnel(2, "tunnel", 3).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    assert_eq!(bench.recorded_for(), Some(Way::Tunnel(2)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whatever_ends_the_session_ends_the_recording() {
    for how in ["stop", "revoked", "lease", "enrollment"] {
        let (mut bench, mut line) = Bench::with_tone(HEARS).await;
        bench.say(&mut line, SOUND_PLEASE).await;
        let recording = bench.live().sound.as_ref().unwrap().1.watch();
        assert!(recording(), "{how}");
        match how {
            "stop" => bench.core.command(Command::End { session_id: bench.id }).await,
            "revoked" => bench.signal("session.revoked", json!({"reason": "device_revoked"})).await,
            "lease" => {
                bench.core.sessions.get_mut(&bench.id).unwrap().lease_until = Instant::now();
                bench.core.tick();
            }
            _ => bench.core.forget_enrollment().unwrap(),
        }
        assert!(bench.ended().is_some() && !recording(), "{how}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_tunnel_the_sound_is_as_it_was() {
    let mut bench = Bench::new(HEARS, None).await;
    bench.core.config.audio = AudioMode::Tone;
    bench.hello(json!({})).await;
    bench.run(MOMENT).await;
    assert_eq!(bench.recorded_for(), None);
    bench.rtc_is(PeerConnectionState::Connected).await;
    assert_eq!(bench.recorded_for(), Some(Way::Rtc));
    // It goes on over a short break, and stops at the word also during one.
    bench.rtc_is(PeerConnectionState::Disconnected).await;
    assert_eq!(bench.recorded_for(), Some(Way::Rtc));
    bench.rtc_says(r#"{"t":"nosound"}"#).await;
    assert_eq!(bench.recorded_for(), None);
    bench.rtc_is(PeerConnectionState::Connected).await;
    assert_eq!(bench.recorded_for(), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sound_that_cannot_be_recorded_is_told_once_and_not_tried_again() {
    let (mut bench, mut line) = Bench::with_tone(HEARS).await;
    bench.say(&mut line, SOUND_PLEASE).await;
    bench.rtc(RtcEvent::AudioCapture(false)).await;
    bench.rtc(RtcEvent::AudioCapture(false)).await;
    assert_eq!(bench.recorded_for(), None);
    let told = |b: &Bench| {
        b.events.lock().unwrap().iter().filter(|e| matches!(e, Event::Error { code, .. } if code == "AUDIO_UNAVAILABLE")).count()
    };
    assert_eq!((told(&bench), bench.ended()), (1, None));
    bench.say(&mut line, &word("rtc", 2)).await;
    bench.say(&mut line, &word("tunnel", 3)).await;
    assert_eq!((told(&bench), bench.recorded_for()), (1, None));
}
