//! The engine's one loop: commands from the app, messages from the server, and events from
//! the WebRTC connections all arrive here, one at a time.

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use futures_util::{SinkExt, StreamExt};
use libwebrtc::peer_connection_factory::native::PeerConnectionFactoryExt as _;
use libwebrtc::prelude::*;
use remvanta_protocol::{self as protocol, BindingCheck, Grant, PeerBinding, Role, wire};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc,
};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
use uuid::Uuid;

use crate::{
    api::{Api, ApiError, Auth},
    audio::{AudioMode, Recording},
    clipboard::{self, ClipboardMode},
    devkey::Key,
    files::{self, Transfers},
    grant::{Asked, Here, Judged, UNATTENDED_REFUSED, judge, note_answer, note_request, now_unix, unix},
    input::{self, InputEvent, InputMode, InputSink},
    outbox::Outbox,
    rtc::{Emit, Peer, RtcEvent},
    store::{Identity, Pin, Store},
};

mod asking;
mod knock;
mod paths;
#[cfg(test)]
mod refused_tests;

pub use asking::Asking;
pub(crate) use asking::{Kept, needs_confirming};
use paths::{Allowance, Paths, Way, Word};

const APP_CLIENT_ID: &str = "remvanta-desktop";
const HEARTBEAT: Duration = Duration::from_secs(15);
/// A device token lasts ten minutes; come back with a new one before that.
/// Clipboard requests a host answers in one session.
const MAX_CLIPBOARD_REQUESTS: u32 = 200;
/// How many questions about its screens a host answers in one session.
const MAX_DISPLAY_REQUESTS: u32 = 1000;
/// How many times a controller asks for the host's screens before it gives up.
const DISPLAY_ASKS: u32 = 10;
/// Ticks (seconds) between two looks for an update, and before the first.
const UPDATE_EVERY: u64 = 24 * 60 * 60;
const UPDATE_FIRST: u64 = 5;
const ASK_DISPLAYS: &str = r#"{"t":"displays"}"#;
/// Controller to host: the sound is not wanted any more. The host stops recording it.
const NO_SOUND: &[u8] = br#"{"t":"nosound"}"#;
/// Device list: at most this many pages of 100 are read, so a broken cursor cannot loop forever.
const DEVICE_PAGES: usize = 100;
/// How long a person's yes to a request stays good while the server's grant is awaited.
const APPROVAL_LIFE: Duration = Duration::from_secs(120);
/// How much shorter the waits between two sign-ins are. Tests do not wait for minutes.
const HASTE: u32 = if cfg!(test) { 50 } else { 1 };
/// How many files the server is told about one by one: so many at once, and so many a second after that.
/// It closes the connection of a computer that sends 200 messages at once and 50 a second.
const FILE_WORDS: (f64, f64) = (20.0, 5.0);
/// How long the server is heard out when a connection is closed.
const GOODBYE: Duration = Duration::from_secs(2);
const TOKEN_LIFE: Duration = Duration::from_secs(8 * 60);

/// How long one connection to the server is kept before signing in again. A development
/// build takes a shorter time from REMVANTA_TOKEN_LIFE (seconds), so a test can watch a
/// session live through it.
fn token_life() -> Duration {
    if cfg!(debug_assertions)
        && let Some(seconds) = std::env::var("REMVANTA_TOKEN_LIFE").ok().and_then(|v| v.parse::<u64>().ok())
    {
        return Duration::from_secs(seconds.clamp(2, 480));
    }
    TOKEN_LIFE
}

/// One decoded picture, in I420. The slices are only valid during the call.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub y: &'a [u8],
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub stride_y: u32,
    pub stride_u: u32,
    pub stride_v: u32,
}

pub type FrameSink = Arc<dyn Fn(Uuid, &Frame) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Config {
    /// Where this installation keeps its identity. Only the user may read it.
    pub state_dir: PathBuf,
    /// "macos", "windows" or "linux".
    pub platform: String,
    pub os_version: String,
    pub app_version: String,
    /// What the computer is called, as a default device name and in the sign-in page.
    pub computer_name: String,
    /// Whether this installation can share its screen.
    pub can_host: bool,
    pub input: InputMode,
    /// Which clipboard this device passes when a person asks, if any.
    pub clipboard: ClipboardMode,
    /// The folder received files go to. Without one this device passes no files.
    pub files_dir: Option<PathBuf>,
    /// Who does the work with files for a session with `browse`, as the person whose files they are. None: no
    /// session can browse.
    pub files_worker: Option<crate::worker::Worker>,
    /// Send a drawn picture instead of the real screen. For tests and screenshots.
    pub test_pattern: bool,
    /// Host: report a failed capture a second after the picture would start. For tests; a
    /// release build ignores it.
    pub fail_capture: bool,
    /// Whether this device offers the sound it plays, and which sound.
    pub audio: AudioMode,
    /// Controller: play the other computer's sound on this computer's speakers.
    pub audio_playout: bool,
    /// Controller: report what is heard about twice a second, not only when sound starts
    /// and stops. For tests.
    pub audio_stats: bool,
    /// Where this app's updates come from. None in a build that never updates itself: a
    /// development build, and the desktop app, which uses Tauri's updater.
    pub update: Option<crate::update::UpdateConfig>,
    /// The computer's secure hardware for the device key, when the app can reach it.
    pub hardware: Option<crate::devkey::Hardware>,
    /// A new version being tried next to the one that is installed, on a copy of its state
    /// (docs/adr/0019). It signs in like any other, but it takes no sessions, and it never
    /// makes or removes a key in the secure hardware: that key is the installed version's.
    pub trial: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Point the app at a server. Reads its name and pins its signing key.
    SetServer {
        url: String,
    },
    /// Leave the server: signs out, forgets the enrollment and the server's address.
    ForgetServer,
    /// Enroll this installation with a one-time code.
    Enroll {
        code: String,
        name: String,
    },
    /// Add this computer with the one line the console shows: the server's address, a `#`
    /// and a one-time code. Does what `set_server` and `enroll` do, and then sets the switch
    /// for unattended access: on unless `unattended` is false. Pasting the line here is the
    /// act of the person at this computer that turns it on.
    /// Refused on a computer that is added already, under the same rule as `ask_to_join`.
    Join {
        line: String,
        #[serde(default)]
        name: String,
        #[serde(default = "yes")]
        unattended: bool,
        /// The signing key the server must show, from `handover`. With another one nothing changes.
        /// Empty: not known.
        #[serde(default)]
        server_key: String,
    },
    /// Ask a server to add this computer: only its address is needed, and an owner or admin
    /// accepts on its web page. `state` holds the code to compare while it waits. The
    /// switch for unattended access is set as asked for once it is added.
    /// A computer that is added already may ask only while its server refuses it or keeps it only as
    /// an app (`refused` and `app_only` in `state`). Until the yes it stays what it is.
    AskToJoin {
        server: String,
        #[serde(default)]
        name: String,
        #[serde(default = "yes")]
        unattended: bool,
        /// Comes back in `asking`, for whoever wants to know its own request.
        #[serde(default)]
        request: String,
    },
    /// Take that request back.
    StopAsking,
    /// The person here compared the codes. Only needed where `asking` says `confirm`.
    ConfirmAsking {
        code: String,
    },
    /// Enroll this installation as the signed-in person, without a typed code. Only an
    /// owner or admin may: the server refuses anyone else, and the app then asks for a code.
    AddThisDevice {
        name: String,
    },
    /// Take this computer off its server and forget the enrollment here. A server that cannot be told is said
    /// (`SERVER_NOT_TOLD`), and the enrollment is forgotten all the same.
    Unenroll {
        /// Say nothing when the server was not told: a new request to be added follows.
        #[serde(default)]
        quiet: bool,
    },
    /// Ask the server for a line with which another key takes this computer's place: same
    /// name and group, and this enrollment removed at that moment. Answered with `handover`.
    /// The Windows app uses it when the system service takes over the PC.
    Handover,
    /// Start signing a person in through the browser. Answered with `sign_in_url`.
    SignIn,
    SignOut,
    /// Ask for the devices the person may see. Answered with `devices`.
    Devices,
    /// Ask to connect to a device.
    Connect {
        device_id: Uuid,
        capabilities: Vec<String>,
        /// Start without anyone at that computer answering. It must allow that itself.
        #[serde(default)]
        unattended: bool,
    },
    /// The person's answer to a `session_requested`.
    Decide {
        session_id: Uuid,
        approve: bool,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    End {
        session_id: Uuid,
    },
    Input {
        session_id: Uuid,
        input: InputEvent,
    },
    /// Controller: share another of the host's screens (an id from the `displays` event).
    /// Answered with a `displays` event.
    DisplaySelect {
        session_id: Uuid,
        display_id: String,
    },
    /// Look for a newer version now. Answered with `update` events.
    UpdateCheck,
    /// Put the downloaded version in place (after an `update` event with state `ready`).
    /// The app starts itself again when the answer is `installed`.
    UpdateInstall,
    /// Whether the app looks for updates by itself. On until someone turns it off.
    UpdateAutomatic {
        enabled: bool,
    },
    /// Controller: stop or resume playing the other computer's sound here.
    AudioMute {
        session_id: Uuid,
        muted: bool,
    },
    /// Controller: put this computer's clipboard text on the other computer's clipboard.
    /// Answered with a `clipboard` event.
    ClipboardSend {
        session_id: Uuid,
    },
    /// Controller: take the other computer's clipboard text onto this computer's clipboard.
    /// Answered with a `clipboard` event.
    ClipboardFetch {
        session_id: Uuid,
    },
    /// Offers a file to the other computer. Answered with `file` events.
    FileSend {
        session_id: Uuid,
        path: PathBuf,
    },
    /// Controller: take a file the host offered (`file` event with state `offered`).
    FileAccept {
        session_id: Uuid,
        transfer_id: String,
    },
    /// Stops a transfer, or says no to an offered file. What was received of it is removed.
    FileCancel {
        session_id: Uuid,
        transfer_id: String,
    },
    /// The person compared the verification code with the other device's.
    VerifyPeer {
        device_id: Uuid,
    },
    /// Whether this computer accepts session requests at all.
    SetHosting {
        enabled: bool,
    },
    /// Whether this computer may be reached while nobody is there to answer. Off until a
    /// person at this computer turns it on. Turning it off ends unattended sessions.
    SetUnattended {
        enabled: bool,
    },
    /// Whether sessions may pass files and look at the disk at all. On until a person at this
    /// computer turns it off. Turning it off stops what is under way.
    SetFiles {
        enabled: bool,
    },
    /// Send the current `state` again.
    State,
    Shutdown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    State {
        server: String,
        organization: String,
        enrolled: bool,
        device_id: Option<Uuid>,
        device_name: String,
        /// This device's own verification code, to read out to someone.
        verification_code: String,
        signed_in: bool,
        user: Value,
        /// True while the connection to the server is up.
        online: bool,
        hosting: bool,
        unattended: bool,
        /// The local switch for files.
        files: bool,
        /// Where this device's key is kept: `hardware`, `software`, or empty when not enrolled.
        key_protection: String,
        /// The log file, for "Show log file". Empty when none is being written.
        log_file: String,
        /// Set while this computer asks a server to add it.
        asking: Option<Asking>,
        /// Empty, or why the server does not let this computer sign in: `removed` (it was removed
        /// there) or `unknown` (refused again and again, and the server does not say why).
        refused: String,
        /// The system service took this computer's place on the server: nobody can connect to this
        /// program through it. As the server said at the last sign-in, None: it did not say, as before
        /// the first sign-in and with a server before 0.11.
        app_only: Option<bool>,
    },
    SignInUrl {
        url: String,
    },
    Devices {
        items: Value,
    },
    SessionRequested {
        session_id: Uuid,
        user_name: String,
        controller_name: String,
        /// "browser" when the request comes from a web browser, which can only watch.
        controller_platform: String,
        capabilities: Vec<String>,
        expires_at: String,
    },
    Session {
        session_id: Uuid,
        /// "host" or "controller".
        role: String,
        /// "requested", "connecting", "connected", "reconnecting" or "ended".
        state: String,
        peer_device_id: Option<Uuid>,
        peer_name: String,
        /// The other device's code, for the two people to compare.
        verification_code: String,
        /// "verified" or "unverified" (encrypted, key pinned, codes not compared yet).
        trust: String,
        key_protection: String,
        capabilities: Vec<String>,
        /// "direct", "relay" or "" before it is known.
        route: String,
        /// Why it ended, when it did.
        reason: String,
        width: u32,
        height: u32,
        /// Nobody at the host approved this session: the host's own switch allowed it.
        #[serde(default)]
        unattended: bool,
    },
    /// One file transfer changed. `transfer_id` is `out-N` for a file this device sends and
    /// `in-N` for one it receives; `direction` is `sending` or `receiving`; `state` is
    /// `offered`, `active`, `done`, `failed` or `cancelled`. `path` is where a received
    /// file was saved. Never carries file contents.
    File {
        session_id: Uuid,
        transfer_id: String,
        direction: String,
        name: String,
        size: u64,
        done: u64,
        state: String,
        error: String,
        path: String,
    },
    /// One clipboard transfer finished or failed. Never carries the text.
    /// `direction`: `sent` or `received` on the controller; `written` (text arrived on this
    /// computer's clipboard) or `read` (this computer's text was taken) on the host.
    /// `error` is empty, or `not_allowed`, `empty`, `not_text`, `too_large`, `busy`, `failed`.
    Clipboard {
        session_id: Uuid,
        direction: String,
        bytes: usize,
        error: String,
    },
    /// Controller: the host's screens, in its system's order, and the id of the one that is
    /// shared. Comes once after connecting and after each `display_select`. An empty list
    /// means the host offers no choice. A name may be empty.
    Displays {
        session_id: Uuid,
        displays: Vec<input::Display>,
        current: String,
    },
    /// Where the app's own update stands. `state`: `idle`, `checking`, `current`,
    /// `downloading`, `ready` (offer "Restart to update"), `installed` (start the app again),
    /// `manual` (newer version, this build cannot replace itself), `failed`, `unsupported`.
    Update {
        state: String,
        version: String,
        notes: String,
        error: String,
        automatic: bool,
    },
    /// Controller, in a session that was granted `audio`: sound from the other computer
    /// started (`playing` true) or stopped. `hertz` is the pitch of a steady tone, for tests.
    Audio {
        session_id: Uuid,
        playing: bool,
        hertz: u32,
    },
    /// The answer to `handover`: the line to give to the program that takes over.
    Handover {
        join_line: String,
        /// The signing key of that server, as this computer knows it. The program that takes over
        /// gives it to `join`: over plain http nothing else says that it is the same server.
        server_key: String,
    },
    Error {
        code: String,
        message: String,
        session_id: Option<Uuid>,
    },
}

/// A running engine. Dropping it shuts it down.
pub struct Engine {
    commands: mpsc::UnboundedSender<Command>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Starts the engine on its own thread. `events` and `frames` are called from that
    /// thread and its helpers, never from the caller's.
    pub fn start(mut config: Config, events: impl Fn(Event) + Send + Sync + 'static, frames: Option<FrameSink>) -> Result<Engine> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        crate::log::init(&config.state_dir);
        log!("Remvanta {} starting on {} {}", config.app_version, config.platform, config.os_version);
        if config.trial {
            config.hardware = config.hardware.map(|hardware| hardware.read_only());
        }
        let store = Store::open(&config.state_dir)?;
        let (commands, receiver) = mpsc::unbounded_channel();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().thread_name("remvanta-engine").build()?;
        let thread = std::thread::Builder::new().name("remvanta-engine-main".into()).spawn(move || {
            runtime.block_on(Core::new(config, store, Arc::new(events), frames).run(receiver));
        })?;
        Ok(Engine { commands, thread: Some(thread) })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// A command as JSON, as the apps send it: `{"cmd":"connect","device_id":"…",…}`.
    pub fn send_json(&self, command: &str) -> Result<()> {
        self.send(serde_json::from_str(command)?);
        Ok(())
    }

    /// Asks the engine to stop and waits until every session is closed.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

// ------------------------------------------------------------------ inside

enum Internal {
    /// The signaling connection came up (with the device token) or went down. The number is the
    /// connector's: news of an earlier one says nothing about this computer as it is now.
    Online(u64, Option<String>),
    /// What `refused` in `state` is from now on. Empty: a sign-in worked.
    Refused(u64, &'static str),
    /// What `app_only` in `state` is from now on.
    AppOnly(u64, Option<bool>),
    Signal(wire::Envelope),
    /// From one of a session's paths. What came through the tunnel keeps its room until it was dealt with.
    Path(Uuid, Way, RtcEvent, Option<crate::tunnel::Room>),
    /// News from a thread that sends a file.
    File(Uuid, files::Progress),
    /// News from a session's worker.
    Worker(Uuid, files::Update),
    SignedIn(Result<Value, ApiError>),
    /// News of the request with this number to be added.
    Asking(u64, asking::News),
    Tick,
}

/// Who this computer is in one session, as it was when the session began.
struct Own {
    device_id: Uuid,
    key: Arc<Key>,
}

struct Live {
    role: &'static str,
    own: Own,
    grant: Grant,
    peer: wire::Peer,
    peer_key: Vec<u8>,
    trust: protocol::Trust,
    user_name: String,
    ice_servers: Vec<wire::IceServer>,
    own_nonce: [u8; 32],
    peer_nonce: Option<[u8; 32]>,
    rtc: Option<Peer>,
    /// WebRTC is connected now, and how.
    rtc_up: bool,
    rtc_route: &'static str,
    /// Host: the tunnel and what the page says about the paths, in a session with a page that knows it.
    paths: Option<Paths>,
    /// What the server and the app were told last, and when.
    told: (&'static str, &'static str),
    told_at: Option<Instant>,
    /// Host: the keys and buttons that were pressed through the tunnel and are still down.
    held_on_tunnel: HashSet<String>,
    /// Host: exists from the moment the first path works.
    capture: Option<crate::capture::Sharing>,
    /// Host: the recording of its sound while one goes on, and where it goes.
    sound: Option<(Way, Recording)>,
    /// Host: no sound for the rest of the session. The page does not want it, or it cannot be recorded.
    no_sound: bool,
    /// Candidates that arrived before the peer's description was applied.
    early_ice: Vec<wire::RtcIce>,
    /// True once the peer's offer or answer passed every check.
    verified: bool,
    state: &'static str,
    route: &'static str,
    lease_until: Instant,
    renew_every: Duration,
    renewed: Instant,
    size: (u32, u32),
    sink: Option<Box<dyn InputSink>>,
    /// Nobody at the host approved this session.
    unattended: bool,
    /// Controller: the clipboard request that waits for the host's answer, with its size.
    clip_wait: Option<(&'static str, usize)>,
    /// Host: when the last clipboard request was served.
    clip_served: Option<Instant>,
    /// How many clipboard requests this host answered in the session.
    clip_count: u32,
    /// Host: how many questions about its screens it answered in the session.
    /// Controller: how many times it asked without an answer yet.
    display_count: u32,
    /// Controller: the host said which screens it has.
    displays_known: bool,
    /// Controller: whether sound was heard at the last look. None before the first.
    heard: Option<bool>,
    /// Controller: this session made libwebrtc open the speakers.
    plays: bool,
    /// File transfers, once the first one starts.
    files: Option<Transfers>,
    /// Host, beside a tunnel: the way the page chose for them.
    files_way: Option<Way>,
    /// Host, with `browse`: what the session has passed, whichever worker did it.
    counts: Arc<files::Counts>,
    /// Host, with `browse`: what passes the files channel on to the worker.
    relay: Option<crate::worker::Relay>,
    files_of: crate::worker::FirstPerson,
    /// Controller: file offers that came after the host was verified but before the first
    /// picture. They are looked at once the session is connected.
    early_files: Vec<Vec<u8>>,
}

impl Live {
    /// A session that begins. What the server said about it is set after.
    fn new(role: &'static str, grant: Grant, peer: wire::Peer, peer_key: Vec<u8>, own: Own, own_nonce: [u8; 32]) -> Live {
        let now = Instant::now();
        Live {
            role,
            own,
            grant,
            peer,
            peer_key,
            trust: protocol::Trust::Unverified,
            user_name: String::new(),
            ice_servers: Vec::new(),
            own_nonce,
            peer_nonce: None,
            rtc: None,
            rtc_up: false,
            rtc_route: "",
            paths: None,
            told: ("connecting", ""),
            told_at: None,
            held_on_tunnel: HashSet::new(),
            capture: None,
            sound: None,
            no_sound: false,
            early_ice: Vec::new(),
            verified: false,
            state: "connecting",
            route: "",
            lease_until: now,
            renew_every: Duration::from_secs(10),
            renewed: now,
            size: (0, 0),
            sink: None,
            unattended: false,
            clip_wait: None,
            clip_served: None,
            clip_count: 0,
            display_count: 0,
            displays_known: false,
            heard: None,
            plays: false,
            files: None,
            files_way: None,
            counts: Arc::default(),
            relay: None,
            files_of: Default::default(),
            early_files: Vec::new(),
        }
    }
}

struct Tokens {
    access: String,
    access_until: Instant,
}

struct Core {
    config: Config,
    store: Store,
    events: Arc<dyn Fn(Event) + Send + Sync>,
    frames: Option<FrameSink>,
    identity: Identity,
    key: Option<Arc<Key>>,
    pins: HashMap<Uuid, Pin>,
    api: Option<Api>,
    tokens: Option<Tokens>,
    user: Value,
    device_token: Option<String>,
    /// Messages to the server. While it is not reached they wait there for a short time.
    outbox: Outbox,
    connector: Option<tokio::task::JoinHandle<()>>,
    /// How many connectors there were.
    connectors: u64,
    /// Why the server refuses this computer, as `state` says it.
    refused: &'static str,
    /// The server keeps this computer only as an app, as `state` says it.
    app_only: Option<bool>,
    /// Files that came or went and that the server was not told about, by session and direction: how many,
    /// and their bytes. It is told once a second.
    unreported: HashMap<(Uuid, &'static str), (u64, u64)>,
    file_words: Allowance,
    internal: mpsc::UnboundedSender<Internal>,
    internal_rx: Option<mpsc::UnboundedReceiver<Internal>>,
    sessions: HashMap<Uuid, Live>,
    updater: Option<crate::update::Updater>,
    update_ticks: u64,
    /// Requests shown to the person and not answered yet.
    pending: HashMap<Uuid, Asked>,
    /// Requests the person at this computer said yes to, until the server's grant arrives.
    approved: HashMap<Uuid, Asked>,
    /// Sessions closed from here, whose end the server will still announce.
    closed: crate::ending::Closed,
    hosting: bool,
    /// The local switch for unattended access, as the heartbeat reports it.
    unattended: Arc<std::sync::atomic::AtomicBool>,
    /// The local switch for files, for the heartbeat.
    files_on: Arc<std::sync::atomic::AtomicBool>,
    factory: PeerConnectionFactory,
    asked: Option<asking::Asked>,
    /// How many requests to be added went out: the number tells an old one's news apart.
    asks: u64,
}

/// What this device says about itself with every heartbeat, because a person can change a
/// permission or a switch while the app runs.
/// Whether a signaling address is a secure one.
pub(crate) fn secure_socket(address: &str) -> bool {
    address.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("wss://"))
}

/// The address of one of the server's WebSockets, from the server's own.
pub(crate) fn socket_address(server: &str, path: &str) -> Result<String> {
    // "HTTPS://..." is a valid way to write it too.
    let rest = server.get(..4).filter(|start| start.eq_ignore_ascii_case("http")).and_then(|_| server.get(4..));
    Ok(format!("ws{}/ws/v1{path}", rest.ok_or_else(|| anyhow!("bad server address"))?))
}

/// Whether the switch "connect when nobody is here" may be set. Turning it off is always
/// possible, also where this app does not share the computer: a stored yes must not stay.
fn may_set_unattended(can_host: bool, enrolled: bool, enabled: bool) -> bool {
    enrolled && (can_host || !enabled)
}

/// The signaling socket trusts the certificates the computer itself trusts, as the HTTP
/// calls do. A server behind a proxy whose certificate comes from the owner's own authority
/// is reached once that authority is added to the system, the same way a browser is told.
pub(crate) fn system_trust() -> Result<tokio_tungstenite::Connector> {
    use rustls_platform_verifier::ConfigVerifierExt as _;
    Ok(tokio_tungstenite::Connector::Rustls(Arc::new(rustls::ClientConfig::with_platform_verifier()?)))
}

/// What the server is told about the switch: nobody is let in while this computer takes no
/// requests at all. A version that is being tried takes none either, but it speaks for the
/// installed one, whose switch must not look turned off meanwhile.
fn tells_unattended(on: bool, hosting: bool, trial: bool) -> bool {
    on && (hosting || trial)
}

/// Tells the server how this computer stands. A server before 0.11 does not know the word `browse` and
/// refuses all of it, so it is told without. `plain` remembers that.
async fn heartbeat(
    api: &Api,
    config: &Config,
    (unattended, files): (bool, bool),
    plain: &std::sync::atomic::AtomicBool,
    auth: &Auth,
) -> Result<Value, ApiError> {
    use std::sync::atomic::Ordering::Relaxed;
    if !plain.load(Relaxed) {
        let report = status_report(config, unattended, files, true);
        let has_word = report["capabilities"].as_array().is_some_and(|all| all.iter().any(|c| c == "browse"));
        match api.post("/agent/heartbeat", report, auth).await {
            Err(error) if error.status == 400 && has_word => plain.store(true, Relaxed),
            answer => return answer,
        }
    }
    api.post("/agent/heartbeat", status_report(config, unattended, files, false), auth).await
}

fn status_report(config: &Config, unattended: bool, files: bool, browse: bool) -> Value {
    let system = crate::permissions::current();
    let control = match &config.input {
        InputMode::Off => "unknown",
        InputMode::Log(_) => "granted",
        InputMode::System => system.control,
    };
    // A device that sends a drawn picture needs no permission to share it.
    let screen = if config.test_pattern { "granted" } else { system.screen };
    // Whether this computer can record what it plays. Recording asks the system for
    // permission the first time, where the system has such a permission.
    let sound = match config.audio {
        AudioMode::Off => "unknown",
        AudioMode::Tone | AudioMode::Clock => "granted",
        AudioMode::System if config.can_host && crate::audio::available() => "granted",
        AudioMode::System => "unsupported",
    };
    let mut capabilities = Vec::new();
    if config.can_host && screen != "denied" {
        capabilities.push("view");
        if control == "granted" {
            capabilities.push("control");
        }
        if !matches!(config.clipboard, ClipboardMode::Off) {
            capabilities.push("clipboard");
        }
        if config.files_dir.is_some() && files {
            capabilities.push("files");
            if browse && config.files_worker.is_some() {
                capabilities.push("browse");
            }
        }
        if sound == "granted" {
            capabilities.push("audio");
        }
    }
    json!({
        "agent_version": config.app_version, "os_version": config.os_version, "capabilities": capabilities,
        "unattended_enabled": unattended && config.can_host,
        "readiness": {"screen": if config.can_host { screen } else { "unknown" }, "control": control, "audio": sound},
    })
}

fn until(timestamp: &str) -> Instant {
    let left = unix(timestamp).unwrap_or(0).saturating_sub(now_unix());
    Instant::now() + Duration::from_secs(left)
}

impl Core {
    fn new(config: Config, store: Store, events: Arc<dyn Fn(Event) + Send + Sync>, frames: Option<FrameSink>) -> Self {
        let identity = store.identity();
        let (internal, internal_rx) = mpsc::unbounded_channel();
        let updater = config.update.clone().map(|update| {
            let (events, setting) = (events.clone(), config.state_dir.join("update.json"));
            crate::update::Updater::new(update, &config.app_version, &config.state_dir, move |report| {
                let automatic = crate::update::automatic(&setting);
                events(Event::Update {
                    state: report.state.into(),
                    version: report.version,
                    notes: report.notes,
                    error: report.error,
                    automatic,
                });
            })
        });
        Core {
            updater,
            update_ticks: 0,
            api: (!identity.server.is_empty()).then(|| Api::new(&identity.server)),
            key: Key::load(&store, config.hardware.as_ref()).map(Arc::new),
            pins: store.pins(),
            hosting: config.can_host && !config.trial,
            unattended: Arc::new(std::sync::atomic::AtomicBool::new(
                config.can_host && identity.unattended && identity.device_id.is_some(),
            )),
            files_on: Arc::new(std::sync::atomic::AtomicBool::new(!identity.no_files)),
            approved: Default::default(),
            closed: Default::default(),
            config,
            store,
            events,
            frames,
            identity,
            tokens: None,
            user: Value::Null,
            device_token: None,
            unreported: HashMap::new(),
            file_words: Allowance::new(FILE_WORDS),
            outbox: Outbox::default(),
            connector: None,
            connectors: 0,
            refused: "",
            app_only: None,
            internal,
            internal_rx: Some(internal_rx),
            sessions: HashMap::new(),
            pending: HashMap::new(),
            factory: PeerConnectionFactory::default(),
            asked: None,
            asks: 0,
        }
    }

    fn emit(&self, event: Event) {
        (self.events)(event);
    }

    fn error(&self, code: &str, message: &str, session_id: Option<Uuid>) {
        match session_id {
            Some(id) => log!("error {code} in session {id}: {message}"),
            None => log!("error {code}: {message}"),
        }
        self.emit(Event::Error { code: code.to_owned(), message: message.to_owned(), session_id });
    }

    fn api_error(&self, error: &ApiError, session_id: Option<Uuid>) {
        self.error(&error.code, &error.message, session_id);
    }

    fn enrolled(&self) -> bool {
        self.key.is_some() && self.identity.device_id.is_some()
    }

    fn emit_state(&self) {
        self.emit(Event::State {
            server: self.identity.server.clone(),
            organization: self.identity.organization.clone(),
            enrolled: self.enrolled(),
            device_id: self.identity.device_id,
            device_name: self.identity.device_name.clone(),
            verification_code: self.key.as_ref().map(|k| protocol::verification_code(&k.public_key())).unwrap_or_default(),
            signed_in: self.store.refresh_token().is_some(),
            user: self.user.clone(),
            online: self.device_token.is_some(),
            hosting: self.hosting,
            unattended: self.unattended_on(),
            files: !self.identity.no_files,
            key_protection: self.key.as_ref().filter(|_| self.enrolled()).map(|k| k.protection().to_owned()).unwrap_or_default(),
            log_file: crate::log::path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            asking: self.asking(),
            refused: self.refused.to_owned(),
            app_only: self.app_only,
        });
    }

    /// Drops the device key, and removes it from the secure hardware when it lives there.
    fn forget_key(&mut self) {
        self.refused = "";
        self.app_only = None;
        if let Some(key) = self.key.take() {
            key.destroy();
        }
    }

    /// Tells the server that this computer leaves it, so that its entry goes there too. False: the entry stays.
    async fn server_told(&mut self) -> bool {
        // On no server, or taken off already.
        if !self.enrolled() || !self.refused.is_empty() {
            return true;
        }
        for id in self.session_ids() {
            self.end(id, "unenrolled");
        }
        let (Some(api), Some(key), Some(id)) = (self.api.clone(), self.key.as_ref(), self.identity.device_id) else {
            return false;
        };
        // With a sign-in of its own: the connection may just be coming back, and then there is no token.
        let leave = async {
            let answer = sign_in(&api, key, id).await?;
            let auth = Auth { device_token: answer["token"].as_str().map(str::to_owned), access_token: None };
            anyhow::Ok(api.post("/agent/leave", json!({}), &auth).await?)
        };
        // The person waits for this, and so does everything else here.
        let told = tokio::time::timeout(Duration::from_secs(5), leave).await;
        let told = matches!(told, Ok(Ok(_)));
        log!(
            "{}",
            if told { "the server took this computer off its list" } else { "the server could not be told that this computer leaves it" }
        );
        told
    }

    /// Makes this a computer that is on no server. The server's address and the person's sign-in stay.
    fn forget_enrollment(&mut self) -> Result<()> {
        for id in self.session_ids() {
            self.end(id, "unenrolled");
        }
        let forgotten = self.store.forget_device();
        self.identity = self.store.identity();
        self.forget_key();
        self.pins.clear();
        forgotten
    }

    /// The local switch, which only counts on an enrolled computer that can host.
    fn unattended_on(&self) -> bool {
        let on = self.config.can_host && self.identity.unattended && self.enrolled();
        self.unattended.store(tells_unattended(on, self.hosting, self.config.trial), std::sync::atomic::Ordering::Relaxed);
        on
    }

    fn emit_session(&self, id: Uuid, reason: &str) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        self.emit(Event::Session {
            session_id: id,
            role: s.role.to_owned(),
            state: s.state.to_owned(),
            peer_device_id: Some(s.peer.device_id),
            peer_name: s.peer.name.clone(),
            // Worked out here from the key this session is bound to. The server's own text for
            // it is not shown: a server that swapped the key could send the real device's code.
            verification_code: protocol::verification_code(&s.peer_key),
            trust: if s.trust == protocol::Trust::Verified { "verified" } else { "unverified" }.to_owned(),
            key_protection: s.peer.key_protection.clone(),
            capabilities: s.grant.capabilities.clone(),
            route: s.route.to_owned(),
            reason: reason.to_owned(),
            width: s.size.0,
            height: s.size.1,
            unattended: s.unattended,
        });
    }

    fn session_ids(&self) -> Vec<Uuid> {
        self.sessions.keys().copied().collect()
    }

    fn send(&self, kind: &str, session_id: Uuid, payload: Value) {
        self.outbox.send(wire::Envelope::new(kind, Some(session_id), payload));
    }

    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        let mut internal = self.internal_rx.take().expect("started once");
        let ticker = self.internal.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(1));
            while ticker.send(Internal::Tick).is_ok() {
                interval.tick().await;
            }
        });
        // A version that is being tried leaves it: the copy of its key's handle names the installed
        // version's key.
        if !self.config.trial {
            self.store.drop_direct(self.config.hardware.as_ref());
        }
        // Before the server is called, because it may find that this computer is another one by now.
        self.go_on_asking();
        self.start_connector();
        if self.store.refresh_token().is_some()
            && let Ok(access) = self.access().await
            && let Some(api) = &self.api
        {
            self.user = api
                .get("/me", &Auth { access_token: Some(access), ..Auth::default() })
                .await
                .map(|v| v["user"].clone())
                .unwrap_or(Value::Null);
        }
        self.emit_state();
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    None | Some(Command::Shutdown) => break,
                    Some(command) => self.command(command).await,
                },
                Some(event) = internal.recv() => self.internal(event).await,
            }
        }
        // A request to be added stays: the next start goes on with it.
        for id in self.session_ids() {
            self.end(id, "app_closed");
        }
        // Give the last messages a moment to leave before the connection is dropped.
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Some(connector) = self.connector.take() {
            connector.abort();
        }
    }

    // -------------------------------------------------------------- server connection

    /// Keeps this device signed in and connected for as long as it is enrolled.
    fn start_connector(&mut self) {
        if let Some(old) = self.connector.take() {
            old.abort();
        }
        self.outbox.clear();
        self.device_token = None;
        self.connectors += 1;
        let number = self.connectors;
        let (Some(api), Some(key), Some(device_id)) = (self.api.clone(), self.key.clone(), self.identity.device_id) else {
            return;
        };
        let (server, internal, outbox, config) =
            (self.identity.server.clone(), self.internal.clone(), self.outbox.clone(), self.config.clone());
        let unattended = self.unattended.clone();
        self.unattended_on();
        let files_on = self.files_on.clone();
        files_on.store(!self.identity.no_files, std::sync::atomic::Ordering::Relaxed);
        self.connector = Some(tokio::spawn(async move {
            let mut wait = Duration::from_secs(1);
            let mut refusals = 0u32;
            loop {
                let started = Instant::now();
                let ended = connect_once(
                    &api,
                    &server,
                    &key,
                    device_id,
                    &config,
                    &unattended,
                    &files_on,
                    (number, &internal),
                    &outbox,
                    &mut refusals,
                )
                .await;
                match &ended {
                    Ok(Over::Token) => log!("the device token ran out; signing in to the server again"),
                    Ok(Over::Closed) => log!("the server closed the connection; signing in to it again"),
                    Err(error) => log!("the connection to the server ended after {} s: {error:#}", started.elapsed().as_secs()),
                }
                if internal.send(Internal::Online(number, None)).is_err() {
                    return;
                }
                if let Some(refused) = ended.as_ref().err().and_then(|error| error.downcast_ref::<knock::Refused>()) {
                    refusals = refusals.saturating_add(1);
                    if let Some(word) = knock::refused_as(&refused.0.code, refusals) {
                        let _ = internal.send(Internal::Refused(number, word));
                    }
                }
                // The server counts refused sign-ins by address: a version that is being tried
                // and is refused must not shut the door for the other computers here.
                if config.trial && refusals >= 2 {
                    log!("the server refuses this version; it does not ask again");
                    return;
                }
                // The token ran out: this is no interruption, so nobody should notice one.
                if matches!(ended, Ok(Over::Token)) {
                    wait = Duration::from_secs(1);
                    continue;
                }
                // A connection that lasted, or that the server closed, is not a failure: come
                // straight back.
                let how = knock::Ended::of(&ended, started.elapsed());
                wait = knock::next_wait(wait, how, refusals);
                tokio::time::sleep(knock::spread(wait, how) / HASTE).await;
            }
        }));
    }

    /// A valid access token for the signed-in person, refreshed when it is about to end.
    async fn access(&mut self) -> Result<String, ApiError> {
        if let Some(tokens) = &self.tokens
            && tokens.access_until > Instant::now() + Duration::from_secs(30)
        {
            return Ok(tokens.access.clone());
        }
        let signed_out = || ApiError { status: 401, ..ApiError::new("SIGNED_OUT", "Sign in first.") };
        let api = self.api.clone().ok_or_else(signed_out)?;
        let refresh = self.store.refresh_token().ok_or_else(signed_out)?;
        match api.post("/apps/token", json!({"grant_type": "refresh_token", "refresh_token": refresh}), &Auth::default()).await {
            Ok(tokens) => {
                self.keep_tokens(&tokens);
                Ok(self.tokens.as_ref().map(|t| t.access.clone()).unwrap_or_default())
            }
            Err(error) if error.status == 400 || error.status == 401 => {
                // The sign-in was ended on the server, or the token was used elsewhere.
                let _ = self.store.save_refresh_token(None);
                self.tokens = None;
                self.user = Value::Null;
                self.emit_state();
                Err(signed_out())
            }
            Err(error) => Err(error),
        }
    }

    fn keep_tokens(&mut self, tokens: &Value) {
        let life = tokens["expires_in"].as_u64().unwrap_or(60);
        self.tokens = Some(Tokens {
            access: tokens["access_token"].as_str().unwrap_or_default().to_owned(),
            access_until: Instant::now() + Duration::from_secs(life),
        });
        let _ = self.store.save_refresh_token(tokens["refresh_token"].as_str());
    }

    // -------------------------------------------------------------- commands

    async fn command(&mut self, command: Command) {
        match command {
            Command::State => self.emit_state(),
            Command::SetServer { url } => drop(self.set_server(&url, "").await),
            Command::Enroll { code, name } => {
                if let Err(error) = self.enroll(&code, &name).await {
                    self.api_error(&error, None);
                }
                self.emit_state();
            }
            Command::Join { line, name, unattended, server_key } => {
                if let Some((code, message)) = self.already_added() {
                    self.error(code, message, None);
                    return self.emit_state();
                }
                let (address, code) = match crate::api::parse_join_line(&line) {
                    Ok(parts) => parts,
                    Err((code, message)) => return self.error(code, message, None),
                };
                // set_server says what went wrong itself; go on only when it took the address.
                if !self.set_server(&address, &server_key).await {
                    return;
                }
                match self.enroll(&code, &name).await {
                    Ok(()) if unattended && self.config.can_host => {
                        self.identity.unattended = true;
                        if let Err(error) = self.store.save_identity(&self.identity) {
                            self.identity.unattended = false;
                            self.error("STORAGE", &format!("Could not save the setting: {error}"), None);
                        }
                        log!("this computer was added with one line; people in its group can connect when nobody is here");
                    }
                    Ok(()) => {}
                    Err(error) => self.api_error(&error, None),
                }
                self.emit_state();
            }
            Command::AskToJoin { server, name, unattended, request } => self.ask_to_join(&server, &name, unattended, request),
            Command::StopAsking => {
                self.stop_asking();
                self.emit_state();
            }
            Command::ConfirmAsking { code } => self.confirm_asking(&code),
            Command::ForgetServer => {
                // A later yes must not bring back what the person here removes.
                self.stop_asking();
                for id in self.session_ids() {
                    self.end(id, "unenrolled");
                }
                if let (Some(api), Ok(access)) = (self.api.clone(), self.access().await) {
                    let _ =
                        api.call("DELETE", "/account/apps/current", None, &Auth { access_token: Some(access), ..Auth::default() }).await;
                }
                let forgotten = self.store.forget_device().and(self.store.save_refresh_token(None));
                self.identity = Identity { no_files: self.identity.no_files, ..Identity::default() };
                if let Err(error) = forgotten.and(self.store.save_identity(&self.identity)) {
                    self.error("STORE", &format!("The server could not be removed from this computer completely: {error}"), None);
                }
                self.forget_key();
                self.pins.clear();
                self.tokens = None;
                self.user = Value::Null;
                self.api = None;
                self.start_connector();
                self.emit_state();
            }
            Command::AddThisDevice { name } => {
                let code = async {
                    let groups = self.person_call("GET", "/groups", None).await?;
                    let group = groups["items"][0]["id"].clone();
                    let made = self.person_call("POST", "/enrollments", Some(json!({"group_id": group}))).await?;
                    Ok::<_, ApiError>(made["code"].as_str().unwrap_or_default().to_owned())
                }
                .await;
                let result = match code {
                    Ok(code) => self.enroll(&code, &name).await,
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    self.api_error(&error, None);
                }
                self.emit_state();
            }
            Command::Unenroll { quiet } => {
                self.stop_asking();
                if !self.server_told().await && !quiet {
                    self.error(
                        "SERVER_NOT_TOLD",
                        "It was removed here, but its server could not be told. Remove its entry on the server's web page too.",
                        None,
                    );
                }
                if let Err(error) = self.forget_enrollment() {
                    self.error("STORE", &format!("This computer could not be removed completely: {error}"), None);
                }
                self.start_connector();
                self.emit_state();
            }
            Command::Handover => {
                let (Some(api), Some(token)) = (self.api.clone(), self.device_token.clone()) else {
                    return self.error("OFFLINE", "This computer is not connected to its server right now. Try again in a moment.", None);
                };
                match api.post("/agent/handover", json!({}), &Auth { device_token: Some(token), access_token: None }).await {
                    // Only the code is taken from the answer. The line is made with the address
                    // this computer already trusts, so the answer cannot send it elsewhere.
                    Ok(answer) => match answer["code"].as_str() {
                        Some(code) => {
                            log!("asked the server to let another program take this computer's place");
                            self.emit(Event::Handover {
                                join_line: format!("{}#{code}", self.identity.server),
                                server_key: self.identity.signing_key.clone(),
                            });
                        }
                        None => self.error("BAD_RESPONSE", "The server sent an answer the app could not read.", None),
                    },
                    Err(error) => self.api_error(&error, None),
                }
            }
            Command::SignIn => self.sign_in().await,
            Command::SignOut => {
                // Two separate things: the server ends this app's sign-in, and this computer
                // forgets it. Both are always tried, and each failure is said.
                let revoked = match (self.api.clone(), self.access().await) {
                    (Some(api), Ok(access)) => api
                        .call("DELETE", "/account/apps/current", None, &Auth { access_token: Some(access), ..Auth::default() })
                        .await
                        .is_ok(),
                    _ => false,
                };
                let forgotten = self.store.save_refresh_token(None);
                self.tokens = None;
                self.user = Value::Null;
                self.emit_state();
                if let Err(error) = forgotten {
                    self.error(
                        "SIGN_OUT_INCOMPLETE",
                        &format!(
                            "The sign-in could not be removed from this computer ({error}). Remove this app in the console, under Account."
                        ),
                        None,
                    );
                } else if !revoked {
                    self.error(
                        "SIGN_OUT_UNCONFIRMED",
                        "You are signed out on this computer, but the server could not be told. To be sure, remove this app in the console, under Account.",
                        None,
                    );
                }
            }
            Command::Devices => {
                // The server answers in pages. All of them are read, so that a long list is whole.
                let mut items: Vec<Value> = Vec::new();
                let mut cursor: Option<String> = None;
                let mut failed = None;
                for _ in 0..DEVICE_PAGES {
                    let path = match &cursor {
                        Some(cursor) => format!("/devices?limit=100&cursor={cursor}"),
                        None => "/devices?limit=100".to_owned(),
                    };
                    match self.person_call("GET", &path, None).await {
                        Ok(page) => {
                            items.extend(page["items"].as_array().cloned().unwrap_or_default());
                            cursor = page["next_cursor"].as_str().filter(|c| !c.is_empty()).map(str::to_owned);
                            if cursor.is_none() {
                                break;
                            }
                        }
                        Err(error) => {
                            failed = Some(error);
                            break;
                        }
                    }
                }
                match failed {
                    Some(error) => self.api_error(&error, None),
                    None => self.emit(Event::Devices { items: Value::Array(items) }),
                }
            }
            Command::Connect { device_id, capabilities, unattended } => {
                let mut body = json!({"device_id": device_id, "capabilities": capabilities});
                if unattended {
                    body["unattended"] = json!(true);
                }
                match self.person_call("POST", "/sessions", Some(body)).await {
                    Ok(session) => {
                        if let Some(id) = session["id"].as_str().and_then(|s| Uuid::parse_str(s).ok()) {
                            self.emit(Event::Session {
                                session_id: id,
                                role: "controller".into(),
                                state: "requested".into(),
                                peer_device_id: Some(device_id),
                                peer_name: session["device_name"].as_str().unwrap_or_default().to_owned(),
                                verification_code: String::new(),
                                trust: String::new(),
                                key_protection: String::new(),
                                capabilities,
                                route: String::new(),
                                reason: String::new(),
                                width: 0,
                                height: 0,
                                unattended: false,
                            });
                        } else {
                            self.error("BAD_RESPONSE", "The server sent an answer the app could not read.", None);
                        }
                    }
                    Err(error) => self.api_error(&error, None),
                }
            }
            Command::Decide { session_id, approve, capabilities } => {
                self.approved.retain(|_, a| a.since.elapsed() < APPROVAL_LIFE);
                let Some(granted) = note_answer(&mut self.pending, &mut self.approved, session_id, approve, capabilities) else {
                    return;
                };
                self.send("session.decision", session_id, json!({"approve": approve, "capabilities": granted}));
            }
            Command::End { session_id } => {
                self.pending.remove(&session_id);
                self.approved.remove(&session_id);
                self.end(session_id, "");
            }
            Command::Input { session_id, input } => {
                if let Some(s) = self.sessions.get(&session_id)
                    && s.role == "controller"
                    && s.state == "connected"
                    && s.grant.capabilities.iter().any(|c| c == "control")
                    && input.is_valid()
                    && let (Some(rtc), Ok(text)) = (&s.rtc, serde_json::to_string(&input))
                {
                    rtc.send(input.droppable(), &text);
                }
            }
            Command::FileSend { session_id, path } => {
                // Beside a tunnel the page chooses the way of the files, and hears nothing about them before.
                let early = self.sessions.get(&session_id).is_some_and(|s| s.paths.is_some() && s.files_way.is_none());
                let update = match self.transfers(session_id, false) {
                    Some(transfers) if !early => transfers.send_file(&path),
                    _ => files::Update {
                        id: String::new(),
                        direction: "sending",
                        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                        size: 0,
                        done: 0,
                        state: "failed",
                        error: if early { "not_ready" } else { "not_allowed" }.into(),
                        path: String::new(),
                    },
                };
                self.file_update(session_id, update);
            }
            Command::FileAccept { session_id, transfer_id } => {
                if let Some(update) = self.transfers(session_id, false).and_then(|t| t.accept(&transfer_id)) {
                    self.file_update(session_id, update);
                }
            }
            Command::FileCancel { session_id, transfer_id } => {
                if let Some(update) = self.transfers(session_id, false).and_then(|t| t.cancel(&transfer_id)) {
                    self.file_update(session_id, update);
                }
            }
            Command::DisplaySelect { session_id, display_id } => {
                if let Some(s) = self.sessions.get(&session_id)
                    && s.role == "controller"
                    && s.state == "connected"
                    && let (Some(rtc), Ok(text)) = (&s.rtc, serde_json::to_string(&input::ScreenRequest::Display { id: display_id }))
                {
                    rtc.send(false, &text);
                }
            }
            Command::UpdateCheck => match &self.updater {
                Some(updater) => updater.check(),
                None => self.emit(Event::Update {
                    state: "unsupported".into(),
                    version: String::new(),
                    notes: String::new(),
                    error: String::new(),
                    automatic: false,
                }),
            },
            Command::UpdateInstall => {
                if let Some(updater) = self.updater.clone() {
                    // Off this thread: on Windows the call ends the program.
                    std::thread::spawn(move || updater.install());
                }
            }
            Command::UpdateAutomatic { enabled } => {
                if let Some(updater) = &self.updater {
                    if let Err(error) = updater.set_automatic(enabled) {
                        self.error("STORAGE", &format!("Could not save the setting: {error:#}"), None);
                    }
                    let last = updater.last();
                    self.emit(Event::Update {
                        state: last.state.into(),
                        version: last.version,
                        notes: last.notes,
                        error: last.error,
                        automatic: updater.automatic(),
                    });
                }
            }
            Command::AudioMute { session_id, muted } => {
                if let Some(rtc) = self.sessions.get(&session_id).filter(|s| s.role == "controller").and_then(|s| s.rtc.as_ref()) {
                    rtc.set_muted(muted);
                }
            }
            Command::ClipboardSend { session_id } => self.clipboard_ask(session_id, "sent"),
            Command::ClipboardFetch { session_id } => self.clipboard_ask(session_id, "received"),
            Command::VerifyPeer { device_id } => {
                if let Some(pin) = self.pins.get_mut(&device_id) {
                    pin.verified = true;
                    let _ = self.store.save_pins(&self.pins);
                }
                let ids: Vec<Uuid> = self.sessions.iter().filter(|(_, s)| s.peer.device_id == device_id).map(|(id, _)| *id).collect();
                for id in ids {
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.trust = protocol::Trust::Verified;
                    }
                    self.emit_session(id, "");
                }
            }
            Command::SetHosting { enabled } => {
                self.hosting = enabled && self.config.can_host && !self.config.trial;
                if !self.hosting {
                    // Not hosting any more: a yes given earlier is withdrawn with it.
                    self.approved.clear();
                }
                self.emit_state();
            }
            Command::SetFiles { enabled } => {
                self.identity.no_files = !enabled;
                if let Err(error) = self.store.save_identity(&self.identity) {
                    // Not kept: off now, and said so. A stored yes is never made up.
                    self.error("STORAGE", &format!("Could not save the setting: {error}"), None);
                }
                self.files_on.store(enabled, std::sync::atomic::Ordering::Relaxed);
                if !enabled {
                    // Every file stops, and what is not complete is removed. What was passed still counts.
                    let mut stopped = Vec::new();
                    for (id, s) in self.sessions.iter_mut().filter(|(_, s)| s.role == "host") {
                        stopped.extend(s.files.as_mut().map(Transfers::cut).unwrap_or_default().into_iter().map(|update| (*id, update)));
                        if s.relay.take().is_some()
                            && let Some(wire) = s.files_wire()
                        {
                            wire.send(files::gone("off").as_bytes(), false);
                        }
                    }
                    for (id, update) in stopped {
                        self.file_update(id, update);
                    }
                }
                self.emit_state();
            }
            Command::SetUnattended { enabled } => {
                if !may_set_unattended(self.config.can_host, self.enrolled(), enabled) {
                    return self.emit_state();
                }
                self.identity.unattended = enabled;
                if let Err(error) = self.store.save_identity(&self.identity) {
                    self.identity.unattended = false;
                    self.error("STORAGE", &format!("Could not save the setting: {error}"), None);
                }
                self.emit_state();
                // The connection task sees the change within a second and tells the server.
                if !self.identity.unattended {
                    let open: Vec<Uuid> =
                        self.sessions.iter().filter(|(_, s)| s.role == "host" && s.unattended).map(|(id, _)| *id).collect();
                    for id in open {
                        self.end(id, "unattended_off");
                    }
                }
            }
            Command::Shutdown => {}
        }
    }

    /// A call made as the signed-in person from this enrolled installation.
    async fn person_call(&mut self, method: &str, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
        let access = self.access().await?;
        let api = self.api.clone().ok_or_else(|| ApiError::new("NO_SERVER", "Choose a server first."))?;
        api.call(method, path, body, &Auth { access_token: Some(access), device_token: self.device_token.clone() }).await
    }

    /// Whether this computer took that server. `server_key`: the signing key it must show, or empty.
    async fn set_server(&mut self, url: &str, server_key: &str) -> bool {
        let url = match crate::api::server_address(url) {
            Ok(url) => url,
            Err((code, message)) => {
                self.error(code, message, None);
                return false;
            }
        };
        let taken = match Api::new(&url).get("/server/info", &Auth::default()).await {
            Ok(info) if info["name"] == "Remvanta" => self.take_server(&url, &info, server_key),
            Ok(_) => Err(ApiError::new("NOT_REMVANTA", "That address did not answer as a Remvanta server.")),
            Err(error) => Err(error),
        };
        if let Err(error) = &taken {
            self.api_error(error, None);
        }
        self.emit_state();
        taken.is_ok()
    }

    /// Makes this the server of this computer. `info` is what it said about itself, and `server_key` the
    /// signing key it must show, or empty.
    fn take_server(&mut self, url: &str, info: &Value, server_key: &str) -> Result<(), ApiError> {
        let signing_key = info["signing_key"].as_str().unwrap_or_default().to_owned();
        if !server_key.is_empty() && signing_key != server_key {
            return Err(ApiError::new("SERVER_KEY_CHANGED", "This server's signing key is not the one the hand-over names."));
        }
        if self.enrolled() && self.identity.server == url && self.identity.signing_key != signing_key {
            return Err(ApiError::new("SERVER_KEY_CHANGED", "This server's signing key is not the one this device enrolled with."));
        }
        if self.identity.server != url {
            self.stop_asking();
            // Another server: nothing from the old one carries over. If the old sign-in
            // cannot be removed it must not be offered to the new server, so stop here.
            if let Err(error) = self.store.save_refresh_token(None) {
                return Err(ApiError::new("STORE", &format!("The sign-in for the old server could not be removed: {error}")));
            }
            let _ = self.store.forget_device();
            self.forget_key();
            self.pins.clear();
            self.tokens = None;
            self.user = Value::Null;
            self.identity = Identity { no_files: self.identity.no_files, ..Identity::default() };
        }
        self.identity.server = url.to_owned();
        self.identity.organization = info["organization"].as_str().unwrap_or_default().to_owned();
        self.identity.signing_key = signing_key;
        let _ = self.store.save_identity(&self.identity);
        self.api = Some(Api::new(url));
        self.start_connector();
        Ok(())
    }

    /// Makes this the key and id of this computer on its server. A key that cannot be kept is removed.
    fn take_device(&mut self, key: Arc<Key>, id: Uuid, name: String) -> Result<(), ApiError> {
        // The switch is off: what an earlier enrollment had does not count for this one.
        let identity = Identity { device_id: Some(id), device_name: name, unattended: false, ..self.identity.clone() };
        if let Err(NotKept { error, .. }) = self.keep_device(&key, &identity, false) {
            key.destroy();
            return Err(ApiError::new("STORE", &format!("Could not save the device key: {error}")));
        }
        // The yes of an earlier request must not replace this one at the next start.
        self.forget_asking();
        self.use_device(key, identity);
        Ok(())
    }

    /// Writes who this computer is from now on. After an error the files say what they said before,
    /// also about the person's sign-in, unless `as_before` is false.
    fn keep_device(&self, key: &Key, identity: &Identity, new_server: bool) -> Result<(), NotKept> {
        let (before, sign_in) = (self.store.key_files(), self.store.refresh_token());
        let kept = key.save(&self.store).and_then(|()| {
            if new_server {
                // The person's sign-in must never be offered to another server.
                self.store.save_refresh_token(None)?;
            }
            self.store.save_identity(identity)
        });
        kept.map_err(|error| {
            let back = self.store.put_key_files(&before).and_then(|()| match &sign_in {
                Some(token) if new_server => self.store.save_refresh_token(Some(token)),
                _ => Ok(()),
            });
            if let Err(error) = &back {
                log!("who this computer was before could not be put back: {error:#}");
            }
            NotKept { error, as_before: back.is_ok() }
        })
    }

    fn use_device(&mut self, key: Arc<Key>, identity: Identity) {
        self.key = Some(key);
        self.identity = identity;
        self.refused = "";
        self.app_only = None;
        self.start_connector();
    }

    async fn enroll(&mut self, code: &str, name: &str) -> Result<(), ApiError> {
        self.stop_asking();
        let api = self.api.clone().ok_or_else(|| ApiError::new("NO_SERVER", "Choose a server first."))?;
        let challenge = api.post("/agent/challenge", json!({}), &Auth::default()).await?;
        let nonce = protocol::decode(challenge["nonce"].as_str().unwrap_or_default())
            .map_err(|_| ApiError::new("BAD_RESPONSE", "The server sent an answer the app could not read."))?;
        let name = if name.trim().is_empty() { self.config.computer_name.clone() } else { name.trim().to_owned() };
        let no_key = |_| ApiError::new("NO_KEY", "This computer could not make a device key.");
        let key = Key::generate(self.config.hardware.as_ref()).map_err(no_key)?;
        let public = key.public_key();
        // From here on a key in the secure hardware exists: every way out without an
        // enrollment removes it again.
        let proof = match key.sign(&protocol::enroll_message(code, &nonce, &public)) {
            Ok(proof) => proof,
            Err(e) => {
                key.destroy();
                return Err(no_key(e));
            }
        };
        let enrolled = api
            .post(
                "/agent/enroll",
                json!({
                    "challenge_id": challenge["challenge_id"], "enrollment_code": code, "name": name, "platform": self.config.platform,
                    "os_version": self.config.os_version, "agent_version": self.config.app_version, "public_key": protocol::encode(&public),
                    "key_protection": key.protection(), "proof": proof,
                }),
                &Auth::default(),
            )
            .await;
        // The server may give another name than the one asked for: a computer that takes
        // another's place keeps that one's name.
        let mut name = name.to_owned();
        let id = enrolled.and_then(|enrolled| {
            if let Some(given) = enrolled["device"]["name"].as_str().filter(|given| !given.is_empty()) {
                name = given.to_owned();
            }
            enrolled["device"]["id"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| ApiError::new("BAD_RESPONSE", "The server sent an answer the app could not read."))
        });
        match id {
            Ok(id) => self.take_device(Arc::new(key), id, name),
            Err(error) => {
                key.destroy();
                Err(error)
            }
        }
    }

    /// Sign-in through the browser: authorization code with PKCE, answered on a loopback
    /// address that only this computer can reach.
    async fn sign_in(&mut self) {
        let Some(api) = self.api.clone() else {
            return self.error("NO_SERVER", "Choose a server first.", None);
        };
        let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)).await else {
            return self.error("NO_LISTENER", "Could not wait for the browser on this computer.", None);
        };
        let Ok(port) = listener.local_addr().map(|a| a.port()) else {
            return;
        };
        let (Ok(verifier), Ok(state)) = (protocol::random::<48>(), protocol::random::<24>()) else {
            return;
        };
        let (verifier, state) = (protocol::encode(&verifier), protocol::encode(&state));
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let mut url = url::Url::parse(&format!("{}/authorize", self.identity.server)).expect("a checked address");
        url.query_pairs_mut()
            .append_pair("client_id", APP_CLIENT_ID)
            .append_pair("redirect_uri", &redirect)
            .append_pair("code_challenge", &protocol::encode(&protocol::sha256(verifier.as_bytes())))
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state)
            .append_pair("app_name", &self.config.computer_name.chars().take(60).collect::<String>());
        self.emit(Event::SignInUrl { url: url.into() });
        let internal = self.internal.clone();
        tokio::spawn(async move {
            let result = async {
                let code = tokio::time::timeout(Duration::from_secs(300), wait_for_code(listener, &state))
                    .await
                    .map_err(|_| ApiError::new("SIGN_IN_TIMEOUT", "Sign-in was not finished in the browser."))??;
                api.post("/apps/token", json!({"grant_type": "authorization_code", "client_id": APP_CLIENT_ID, "code": code, "code_verifier": verifier, "redirect_uri": redirect}), &Auth::default()).await
            }
            .await;
            let _ = internal.send(Internal::SignedIn(result));
        });
    }

    // -------------------------------------------------------------- events

    async fn internal(&mut self, event: Internal) {
        match event {
            Internal::Online(number, _) | Internal::Refused(number, _) | Internal::AppOnly(number, _) if number != self.connectors => {}
            Internal::Refused(_, word) => {
                // Once the server said that this computer was removed, a refusal without a reason is no news.
                if word != self.refused && !(word == "unknown" && self.refused == "removed") {
                    log!("{}", if word.is_empty() { "the server accepts this computer again" } else { "the server refuses this computer" });
                    self.refused = word;
                    self.emit_state();
                }
            }
            Internal::AppOnly(_, app_only) => {
                if app_only != self.app_only {
                    self.app_only = app_only;
                    self.emit_state();
                }
            }
            Internal::Online(_, token) => {
                let was = self.device_token.is_some();
                self.device_token = token;
                if was != self.device_token.is_some() {
                    log!("{}", if was { "no longer connected to the server" } else { "connected to the server" });
                    self.emit_state();
                }
            }
            Internal::SignedIn(Ok(tokens)) => {
                self.keep_tokens(&tokens);
                if let Ok(me) = self.person_call("GET", "/me", None).await {
                    self.user = me["user"].clone();
                }
                self.emit_state();
            }
            Internal::SignedIn(Err(error)) => self.api_error(&error, None),
            Internal::Signal(envelope) => self.signal(envelope).await,
            Internal::Asking(number, news) => self.asking_news(number, news),
            Internal::Path(id, way, event, room) => self.on_path(id, way, event, room).await,
            Internal::File(id, progress) => {
                if let Some(update) = self.sessions.get_mut(&id).and_then(|s| s.files.as_mut()).and_then(|t| t.progress(progress)) {
                    self.file_update(id, update);
                }
            }
            Internal::Worker(id, update) => self.file_update(id, update),
            Internal::Tick => self.tick(),
        }
    }

    fn tick(&mut self) {
        // A few seconds after the start and then once a day, when the person left that on.
        if let Some(updater) = &self.updater {
            if self.update_ticks == 0 {
                // So that the app's switch shows the stored choice before anything is looked for.
                let last = updater.last();
                self.emit(Event::Update {
                    state: last.state.into(),
                    version: last.version,
                    notes: last.notes,
                    error: last.error,
                    automatic: updater.automatic(),
                });
            }
            if self.update_ticks % UPDATE_EVERY == UPDATE_FIRST && updater.automatic() {
                updater.check();
            }
            self.update_ticks += 1;
        }
        let now = Instant::now();
        let mut expired = Vec::new();
        let mut renew = Vec::new();
        for (id, s) in &mut self.sessions {
            // The question about the host's screens is asked again until it is answered: the
            // channel it travels on may open a moment after the first picture.
            if s.role == "controller" && s.state == "connected" && !s.displays_known && s.display_count < DISPLAY_ASKS {
                s.display_count += 1;
                if let Some(rtc) = &s.rtc {
                    rtc.send(false, ASK_DISPLAYS);
                }
            }
            if now >= s.lease_until {
                expired.push(*id);
            } else if now.duration_since(s.renewed) >= s.renew_every {
                s.renewed = now;
                renew.push(*id);
            }
        }
        for id in renew {
            self.send("lease.renew", id, json!({}));
        }
        for id in expired {
            // No renewal reached us in time: stop on our own, whatever the peer does.
            self.end(id, "lease_expired");
        }
        // While the server is away one sum says it all later.
        if self.device_token.is_some() {
            self.report_files(None);
        }
        self.tick_paths();
    }

    async fn signal(&mut self, envelope: wire::Envelope) {
        let Some(id) = envelope.session_id else {
            if envelope.kind == "error" {
                self.error(
                    envelope.payload["code"].as_str().unwrap_or("ERROR"),
                    envelope.payload["message"].as_str().unwrap_or_default(),
                    None,
                );
            }
            return;
        };
        match envelope.kind.as_str() {
            "session.requested" => {
                let Ok(request) = serde_json::from_value::<wire::SessionRequested>(envelope.payload) else {
                    return;
                };
                if !self.hosting {
                    return self.send("session.decision", id, json!({"approve": false}));
                }
                // After a reconnect the server asks again before it reads the answer that
                // waited here. The person is not asked twice.
                if self.outbox.answered(id) {
                    log!("session {id}: asked again, the answer is on its way");
                    return;
                }
                let asked = Asked {
                    controller: request.controller.device_id,
                    capabilities: request.requested_capabilities.clone(),
                    since: Instant::now(),
                };
                if !note_request(&mut self.pending, id, asked) {
                    log!("session {id}: asked again, the question is still open");
                    return;
                }
                log!("session {id}: a request to connect arrived");
                self.emit(Event::SessionRequested {
                    session_id: id,
                    user_name: request.user.name,
                    controller_name: request.controller.name,
                    controller_platform: request.controller.platform,
                    capabilities: request.requested_capabilities,
                    expires_at: request.expires_at,
                });
            }
            "session.authorized" => {
                let Ok(authorized) = serde_json::from_value::<wire::SessionAuthorized>(envelope.payload) else {
                    return;
                };
                // The server sends this again after a reconnect. A session that is already
                // running is not started, judged or labelled a second time.
                if self.sessions.contains_key(&id) {
                    return;
                }
                // Nor is a session this computer already closed brought back. The server still
                // holds it open because our word that it ended never arrived (the connection
                // was down): say it again.
                if let Some(detail) = self.closed.detail(id).map(str::to_owned) {
                    log!("session {id}: the server offered a session this computer had closed; telling it again");
                    let payload = if detail.is_empty() { json!({}) } else { json!({"detail": detail}) };
                    self.send("session.end", id, payload);
                    return;
                }
                // This version is only being tried, and the one that is installed is back soon.
                if authorized.role == "host" && self.config.trial {
                    log!("session {id}: refused, this computer cannot take it now");
                    self.send("session.end", id, json!({"detail": "connection_failed"}));
                    return self.closed.note(id, "connection_failed");
                }
                self.pending.remove(&id);
                // A yes counts for a short while only. A grant that arrives long after it, when the
                // person may have left, is treated as one that nobody here approved.
                let asked_here = self.approved.remove(&id).filter(|a| a.since.elapsed() < APPROVAL_LIFE);
                if let Err(reason) = self.authorized(id, authorized, asked_here) {
                    let unattended = reason.to_string().starts_with(UNATTENDED_REFUSED);
                    self.send("session.end", id, json!({"detail": if unattended { "unattended_refused" } else { "peer_unverified" }}));
                    self.closed.note(id, if unattended { "unattended_refused" } else { "peer_unverified" });
                    if unattended {
                        self.error("UNATTENDED_REFUSED", "A connection that nobody here approved was refused.", Some(id));
                    } else {
                        self.error("PEER_UNVERIFIED", "Identity could not be verified. Connection stopped.", Some(id));
                    }
                    log!("session {id} refused: {reason}");
                    self.emit(Event::Session {
                        session_id: id,
                        role: String::new(),
                        state: "ended".into(),
                        peer_device_id: None,
                        peer_name: String::new(),
                        verification_code: String::new(),
                        trust: String::new(),
                        key_protection: String::new(),
                        capabilities: Vec::new(),
                        route: String::new(),
                        reason: if unattended { "unattended_refused" } else { "peer_unverified" }.into(),
                        width: 0,
                        height: 0,
                        unattended: false,
                    });
                    return;
                }
                self.emit_session(id, "");
                if let Some(s) = self.sessions.get(&id) {
                    log!(
                        "session {id} granted: this computer is the {}, with {}{}",
                        s.role,
                        s.grant.capabilities.join(" "),
                        if s.unattended { ", nobody asked here" } else { "" }
                    );
                }
                let nonce = self.sessions[&id].own_nonce;
                self.send("rtc.hello", id, json!({"nonce": protocol::encode(&nonce)}));
            }
            "rtc.hello" => {
                let nonce: Option<[u8; 32]> =
                    envelope.payload["nonce"].as_str().and_then(|n| protocol::decode(n).ok()).and_then(|n| n.try_into().ok());
                let Some(s) = self.sessions.get_mut(&id) else {
                    return;
                };
                // The nonce is fixed for the session: a second hello cannot replace it.
                if s.peer_nonce.is_some() {
                    return;
                }
                let Some(nonce) = nonce else {
                    return self.unverified(id, "bad hello");
                };
                s.peer_nonce = Some(nonce);
                if s.role != "host" {
                    return;
                }
                // Before the WebRTC offer: a page that gets that one alone knows that there is no tunnel.
                let tunnel = envelope.payload["tunnel"] == 1;
                if tunnel {
                    self.begin_paths(id);
                }
                match self.host_offer(id).await {
                    Err(error) if tunnel => log!("session {id}: no WebRTC, only the tunnel: {error:#}"),
                    Err(error) => self.fail(id, &format!("{error:#}")),
                    Ok(()) => {}
                }
            }
            "rtc.offer" | "rtc.answer" => {
                let Ok(description) = serde_json::from_value::<wire::RtcDescription>(envelope.payload) else {
                    return self.unverified(id, "unreadable description");
                };
                if let Err(error) = self.description(id, envelope.kind == "rtc.offer", description).await {
                    self.unverified(id, &format!("{error:#}"));
                }
            }
            "tunnel.answer" => self.tunnel_answer(id, envelope.payload),
            "rtc.ice" => {
                let Ok(ice) = serde_json::from_value::<wire::RtcIce>(envelope.payload) else {
                    return;
                };
                let Some(s) = self.sessions.get_mut(&id) else {
                    return;
                };
                match (&s.rtc, s.verified) {
                    (Some(rtc), true) => {
                        let _ = rtc.add_candidate(&ice).await;
                    }
                    _ if s.early_ice.len() < 64 => s.early_ice.push(ice),
                    _ => {}
                }
            }
            "lease.renewed" => {
                if let Some(s) = self.sessions.get_mut(&id)
                    && let Some(until_text) = envelope.payload["lease_expires_at"].as_str()
                {
                    s.lease_until = until(until_text);
                }
            }
            "relay.credentials" => {}
            "session.ended" | "session.revoked" => {
                self.pending.remove(&id);
                self.approved.remove(&id);
                let reason = crate::ending::final_reason(
                    envelope.payload["reason"].as_str().unwrap_or("ended"),
                    envelope.payload["detail"].as_str().unwrap_or(""),
                );
                if self.sessions.contains_key(&id) {
                    self.close(id, "ended", &reason);
                } else if !self.closed.seen(id) {
                    self.emit(Event::Session {
                        session_id: id,
                        role: String::new(),
                        state: "ended".into(),
                        peer_device_id: None,
                        peer_name: String::new(),
                        verification_code: String::new(),
                        trust: String::new(),
                        key_protection: String::new(),
                        capabilities: Vec::new(),
                        route: String::new(),
                        reason,
                        width: 0,
                        height: 0,
                        unattended: false,
                    });
                }
            }
            // The end of the session and a last word about it can cross on the way.
            "error" if self.closed.seen(id) => {
                log!("session {id}: the server refused a word that came after its end");
            }
            "error" => self.error(
                envelope.payload["code"].as_str().unwrap_or("ERROR"),
                envelope.payload["message"].as_str().unwrap_or_default(),
                Some(id),
            ),
            _ => {}
        }
    }

    /// Checks the server's grant and the peer's key before anything else happens.
    ///
    /// `asked_here`: a person at this computer approved this session. Without that, a host
    /// goes on only when its own unattended switch is on and it has seen this controller's
    /// key before. The server cannot talk it out of either: what the server says about the
    /// session being attended or not is not trusted here.
    fn authorized(&mut self, id: Uuid, authorized: wire::SessionAuthorized, approved: Option<Asked>) -> Result<()> {
        let own = self.identity.device_id.ok_or_else(|| anyhow!("not enrolled"))?;
        let here = Here {
            own,
            signing_key: &self.identity.signing_key,
            hosting: self.hosting,
            unattended_on: self.unattended_on(),
            pins: &self.pins,
        };
        // Every check is in grant.rs, where a lying server is played against it.
        let Judged { role, peer: expected_peer, grant, peer_key, unattended, trust, first_seen } =
            judge(id, &authorized, approved.as_ref(), &here)?;
        if first_seen {
            self.pins.insert(
                expected_peer,
                Pin { public_key: authorized.peer.public_key.clone(), name: authorized.peer.name.clone(), verified: false, hosted: false },
            );
            self.store.save_pins(&self.pins)?;
        }
        let own = Own { device_id: own, key: self.key.clone().ok_or_else(|| anyhow!("no device key"))? };
        let own_nonce = protocol::random().map_err(|_| anyhow!("no random numbers"))?;
        let mut live = Live::new(role, grant, authorized.peer, peer_key, own, own_nonce);
        live.trust = trust;
        live.user_name = authorized.user.name;
        live.ice_servers = authorized.ice_servers;
        live.lease_until = until(&authorized.lease_expires_at);
        live.renew_every = Duration::from_secs(authorized.lease_renew_seconds.clamp(2, 60));
        live.unattended = unattended;
        self.sessions.insert(id, live);
        Ok(())
    }

    fn rtc_emit(&self, id: Uuid) -> Emit {
        let internal = self.internal.clone();
        Arc::new(move |event| {
            let _ = internal.send(Internal::Path(id, Way::Rtc, event, None));
        })
    }

    fn binding(&self, s: &Live, role: Role, sdp: &str) -> Result<wire::Binding> {
        let own = s.own.device_id;
        let message = PeerBinding {
            role,
            grant: &s.grant,
            signer_device_id: own,
            peer_device_id: s.peer.device_id,
            dtls_fingerprint: protocol::sdp_fingerprint(sdp)?,
            signer_nonce: s.own_nonce,
            peer_nonce: s.peer_nonce.ok_or_else(|| anyhow!("no nonce from the peer yet"))?,
        }
        .message();
        Ok(wire::Binding { v: 1, device_id: own, nonce: protocol::encode(&s.own_nonce), signature: s.own.key.sign(&message)? })
    }

    /// Whether this session has the clipboard and files: only if they were granted, and this computer
    /// passes them at all.
    fn channels(&self, id: Uuid) -> (bool, bool) {
        let Some(s) = self.sessions.get(&id) else { return (false, false) };
        let clipboard = s.may("clipboard") && !matches!(self.config.clipboard, ClipboardMode::Off);
        (clipboard, s.may("files") && self.config.files_dir.is_some() && !self.identity.no_files)
    }

    async fn host_offer(&mut self, id: Uuid) -> Result<()> {
        let emit = self.rtc_emit(id);
        let (clipboard, files) = self.channels(id);
        let Some(s) = self.sessions.get(&id) else {
            return Ok(());
        };
        let audio = s.grant.capabilities.iter().any(|c| c == "audio") && self.config.audio != AudioMode::Off;
        let peer = Peer::host(&self.factory, &s.ice_servers, &emit, clipboard, files, audio)?;
        let sdp = peer.offer().await?;
        let binding = self.binding(s, Role::Offer, &sdp)?;
        self.send("rtc.offer", id, json!({"sdp": sdp, "binding": binding}));
        if let Some(s) = self.sessions.get_mut(&id) {
            s.rtc = Some(peer);
        }
        Ok(())
    }

    /// The peer's offer or answer. Every check of the peer binding runs here, before the
    /// description is given to WebRTC.
    async fn description(&mut self, id: Uuid, is_offer: bool, description: wire::RtcDescription) -> Result<()> {
        let emit = self.rtc_emit(id);
        let frames = self.frames.clone();
        let Some(s) = self.sessions.get(&id) else {
            return Ok(());
        };
        // The host offers and the controller answers. Anything else is not this protocol.
        if s.verified || is_offer != (s.role == "controller") {
            return Err(anyhow!("an unexpected {}", if is_offer { "offer" } else { "answer" }));
        }
        BindingCheck {
            grant: &s.grant,
            role: if is_offer { Role::Offer } else { Role::Answer },
            own_device_id: s.own.device_id,
            peer_device_id: s.peer.device_id,
            peer_public_key: &s.peer_key,
            own_nonce: s.own_nonce,
            peer_nonce: s.peer_nonce.ok_or_else(|| anyhow!("a description before hello"))?,
            now: now_unix(),
        }
        .verify(&description.sdp, &description.binding)?;

        if is_offer {
            // The other computer's sound comes out of this computer's speakers only in a
            // session that was granted it, and only in an app that plays sound at all.
            let plays = s.grant.capabilities.iter().any(|c| c == "audio") && self.config.audio_playout;
            let plays = plays && self.factory.acquire_platform_adm();
            if plays {
                self.factory.set_adm_recording_enabled(false);
                self.factory.set_adm_playout_enabled(true);
            }
            let peer = Peer::controller(&self.factory, &s.ice_servers, &emit, id, frames)?;
            let sdp = peer.answer(&description.sdp).await?;
            let binding = self.binding(s, Role::Answer, &sdp)?;
            self.send("rtc.answer", id, json!({"sdp": sdp, "binding": binding}));
            if let Some(s) = self.sessions.get_mut(&id) {
                s.plays = plays;
                s.rtc = Some(peer);
            }
        } else if let Some(rtc) = &s.rtc {
            rtc.accept_answer(&description.sdp).await?;
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return Ok(());
        };
        s.verified = true;
        self.proved(id);
        let Some(s) = self.sessions.get_mut(&id) else {
            return Ok(());
        };
        let early = std::mem::take(&mut s.early_ice);
        if let Some(rtc) = &s.rtc {
            for ice in &early {
                let _ = rtc.add_candidate(ice).await;
            }
        }
        Ok(())
    }

    /// This controller has now proved its key. In a session a person here approved that is kept as a
    /// record; since 0.3.0 unattended access no longer asks for it.
    fn proved(&mut self, id: Uuid) {
        if let Some(s) = self.sessions.get(&id)
            && s.role == "host"
            && !s.unattended
            && let Some(pin) = self.pins.get_mut(&s.peer.device_id)
            && !pin.hosted
        {
            pin.hosted = true;
            let _ = self.store.save_pins(&self.pins);
        }
    }

    /// Host: starts to capture the screen when the first path works. False: it cannot be shown, and the
    /// session is about to end.
    fn share(&mut self, id: Uuid) -> bool {
        let emit = self.rtc_emit(id);
        let test_pattern = self.config.test_pattern;
        let Some(s) = self.sessions.get_mut(&id) else { return false };
        if s.capture.is_some() {
            return true;
        }
        if !test_pattern && crate::permissions::current().screen == "denied" {
            // Known before trying: say so at once instead of sending nothing.
            emit(RtcEvent::Capture(false));
            return false;
        }
        if cfg!(debug_assertions) && self.config.fail_capture {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(1)).await;
                emit(RtcEvent::Capture(false));
            });
            return false;
        }
        log!("session {id}: starting to share the {}", if test_pattern { "test picture" } else { "screen" });
        s.capture = Some(crate::capture::Sharing::start(test_pattern, move |ok| emit(RtcEvent::Capture(ok))));
        if s.may("control") && s.sink.is_none() {
            s.sink = input::sink(&self.config.input);
        }
        true
    }

    async fn rtc(&mut self, id: Uuid, way: Way, event: RtcEvent) {
        let test_pattern = self.config.test_pattern;
        let fail_capture = cfg!(debug_assertions) && self.config.fail_capture;
        let audio_stats = self.config.audio_stats;
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        match event {
            RtcEvent::Ice(ice) => self.send("rtc.ice", id, serde_json::to_value(ice).unwrap_or(Value::Null)),
            RtcEvent::State(PeerConnectionState::Connected) => {
                if !s.verified {
                    return;
                }
                let Some(rtc) = s.rtc.as_mut() else { return };
                let route = rtc.route().await;
                log!("session {id}: the two computers are connected (route {route})");
                if s.role == "host" {
                    (s.rtc_up, s.rtc_route) = (true, route);
                    // Only now, verified and connected, does the screen leave this computer.
                    if !self.share(id) {
                        return;
                    }
                    self.settle(id);
                    self.take_held(id);
                } else {
                    s.route = route;
                    rtc.adopt_channels();
                    if s.state == "reconnecting" {
                        s.state = "connected";
                        self.send("rtc.state", id, json!({"state": "connected", "route": route}));
                        self.emit_session(id, "");
                    }
                }
            }
            RtcEvent::State(PeerConnectionState::Disconnected) => {
                log!("session {id}: the connection was interrupted");
                if s.role == "host" {
                    s.rtc_up = false;
                    s.broke(crate::tunnel::Path::Rtc);
                    return self.settle(id);
                }
                if s.state == "connected" {
                    s.state = "reconnecting";
                    if let Some(sink) = s.sink.as_mut() {
                        sink.release_all();
                    }
                    self.send("rtc.state", id, json!({"state": "reconnecting"}));
                    self.emit_session(id, "");
                }
            }
            RtcEvent::State(PeerConnectionState::Failed) => {
                if !self.rtc_gone(id) {
                    self.lost(id);
                }
            }
            // Dealt with before it comes here.
            RtcEvent::TunnelGone(_) => {}
            RtcEvent::ClipboardLate(number) => self.clipboard_late(id, number),
            RtcEvent::State(_) => {}
            RtcEvent::FirstFrame(width, height) => {
                log!("session {id}: the first picture arrived, {width} x {height}");
                // The controller is "connected" only once it has really seen the screen.
                s.size = (width, height);
                if let Some(rtc) = s.rtc.as_mut() {
                    rtc.adopt_channels();
                    s.route = rtc.route().await;
                }
                s.state = "connected";
                s.display_count = 1;
                if let Some(rtc) = &s.rtc {
                    rtc.send(false, ASK_DISPLAYS);
                }
                let route = s.route;
                let early = std::mem::take(&mut s.early_files);
                self.send("rtc.state", id, json!({"state": "connected", "route": route}));
                self.emit_session(id, "");
                for data in early {
                    self.files_message(id, &data, false);
                }
            }
            RtcEvent::Resized(width, height) => {
                s.size = (width, height);
                self.emit_session(id, "");
            }
            // The page may have asked before the screens were known.
            RtcEvent::Capture(true) if s.paths.is_some() => {
                if let Some(text) = screens(test_pattern) {
                    s.say(&text);
                }
            }
            RtcEvent::Capture(true) | RtcEvent::AudioCapture(true) => {}
            RtcEvent::AudioCapture(false) => {
                // The session goes on without sound.
                s.sound = None;
                if !std::mem::replace(&mut s.no_sound, true) {
                    self.error("AUDIO_UNAVAILABLE", "This computer's sound could not be recorded.", Some(id));
                }
            }
            RtcEvent::Heard(heard) => {
                if audio_stats || s.heard != Some(heard.playing) {
                    s.heard = Some(heard.playing);
                    self.emit(Event::Audio { session_id: id, playing: heard.playing, hertz: heard.hertz });
                }
            }
            RtcEvent::Capture(false) => {
                let denied = cfg!(target_os = "macos") && !fail_capture && crate::permissions::current().screen == "denied";
                let detail = crate::ending::capture_detail(denied);
                if denied {
                    self.error("PERMISSION_MISSING", "The remote computer needs permission to share its screen.", Some(id));
                } else {
                    self.error("CAPTURE_FAILED", "This computer could not capture its screen.", Some(id));
                }
                self.end(id, detail);
            }
            RtcEvent::Clipboard(data) => self.clipboard_arrived(id, way, data),
            RtcEvent::Files(data, binary) => {
                if s.role == "controller" && s.verified && s.state == "connecting" {
                    if !binary && data.len() <= 2048 && s.early_files.len() < 8 {
                        s.early_files.push(data);
                    }
                    return;
                }
                if self.choose_files_way(id, way) {
                    self.files_message(id, &data, binary);
                }
            }
            RtcEvent::Message(data) => {
                // A move counts in every state: it can come before the news that the connection is back.
                if s.paths.is_some()
                    && data.len() <= 512
                    && let Ok(word) = serde_json::from_slice::<Word>(&data)
                {
                    return self.word(id, way, word);
                }
                // In every state too: it must not begin again after a break.
                if s.role == "host" && data == NO_SOUND {
                    (s.sound, s.no_sound) = (None, true);
                    return;
                }
                if s.state != "connected" {
                    return;
                }
                if s.role != "host" {
                    // The only thing a host says here: which screens it has.
                    if data.len() <= 4096
                        && let Ok(notice) = serde_json::from_slice::<input::ScreenNotice>(&data)
                        && notice.is_valid()
                    {
                        let input::ScreenNotice::Displays { displays, current } = notice;
                        s.displays_known = true;
                        self.emit(Event::Displays { session_id: id, displays, current });
                    }
                    return;
                }
                if data.len() > 512 {
                    return;
                }
                // Looking at another screen needs no more than permission to watch.
                let applies = s.applies(way);
                if let Ok(request) = serde_json::from_slice::<input::ScreenRequest>(&data) {
                    if s.display_count >= MAX_DISPLAY_REQUESTS || (!applies && request != input::ScreenRequest::Displays) {
                        return;
                    }
                    s.display_count += 1;
                    if let input::ScreenRequest::Display { id: wanted } = &request
                        && !test_pattern
                        && crate::capture::choose(wanted)
                        && let Some(sink) = s.sink.as_mut()
                    {
                        // Nothing stays held down on the screen that is left behind.
                        sink.release_all();
                    }
                    if let Some(text) = screens(test_pattern) {
                        s.say(&text);
                    }
                    return;
                }
                // Input is accepted only when the person approved control for this session, and from the
                // path that is used now.
                if !s.may("control") || !applies {
                    return;
                }
                let Ok(input) = serde_json::from_slice::<InputEvent>(&data) else {
                    return;
                };
                if !input.is_valid() {
                    return;
                }
                if let Some(sink) = s.sink.as_mut() {
                    match input {
                        InputEvent::Release => s.let_go(),
                        other => {
                            sink.apply(&other);
                            if way != Way::Rtc {
                                note_held(&mut s.held_on_tunnel, other);
                            }
                        }
                    }
                }
            }
        }
    }

    /// The session's file transfers, if it may pass files right now: connected, granted
    /// `files`, with a channel for them, on a device that has a folder for received files.
    /// `arrived`: for something the other side sent, not for a new wish of this one.
    fn transfers(&mut self, id: Uuid, arrived: bool) -> Option<&mut Transfers> {
        let dir = self.config.files_dir.clone()?;
        let internal = self.internal.clone();
        let off = self.identity.no_files;
        let s = self.sessions.get_mut(&id)?;
        if off && s.role == "host" || !files_pass(s.state, arrived) || !s.grant.capabilities.iter().any(|c| c == "files") {
            return None;
        }
        if s.files.is_none() {
            let wire = s.files_wire()?;
            let notify: files::Notify = Arc::new(move |progress| {
                let _ = internal.send(Internal::File(id, progress));
            });
            // A host takes what it was granted to take. A controller is asked for each file.
            s.files = Some(Transfers::new(dir, s.role == "host", false, wire, notify));
        }
        s.files.as_mut()
    }

    /// A host's session that may browse: its messages are the worker's work. False: it is none of those.
    fn browsing(&mut self, id: Uuid, data: &[u8], binary: bool) -> bool {
        let Some(worker) = self.config.files_worker.clone() else { return false };
        let off = self.identity.no_files;
        let internal = self.internal.clone();
        let Some(s) = self.sessions.get_mut(&id) else { return false };
        let may = |name: &str| s.grant.capabilities.iter().any(|c| c == name);
        // A file put into any folder can be a program that starts at the next sign-in: browsing is worth as
        // much as the mouse and keyboard, so it needs those too.
        if s.role != "host" || !may("browse") || !may("files") || !may("control") {
            return false;
        }
        let Some(wire) = s.files_wire().filter(|_| files_pass(s.state, true)) else { return true };
        let refuse = |code: &str| {
            if let Some(answer) = files::no_answer(data, code).filter(|_| !binary) {
                wire.send(answer.as_bytes(), false);
            }
        };
        if off {
            refuse("off");
            return true;
        }
        if s.relay.as_ref().is_some_and(|relay| relay.message(data, binary)) {
            return true;
        }
        // None yet, or it is over. Only a new wish starts one, not the rest of a file that was under way, and
        // not over and over: each looks anew who has the screen.
        let wish = !binary && files::no_answer(data, "").is_some();
        if !wish || s.relay.as_ref().is_some_and(|relay| relay.since.elapsed() < Duration::from_millis(500)) {
            refuse("busy");
            return true;
        }
        let updates = move |update| drop(internal.send(Internal::Worker(id, update)));
        let relay = crate::worker::Relay::start(worker, s.files_of.clone(), s.counts.clone(), wire.clone(), updates);
        relay.message(data, binary);
        s.relay = Some(relay);
        true
    }

    fn files_message(&mut self, id: Uuid, data: &[u8], binary: bool) {
        if self.browsing(id, data, binary) {
            return;
        }
        let update = self.transfers(id, true).and_then(|t| if binary { t.binary(data) } else { t.text(data) });
        if let Some(update) = update {
            self.file_update(id, update);
        }
    }

    fn file_update(&mut self, id: Uuid, update: files::Update) {
        // The host tells the server about each file that arrived or left: the size, not the name.
        if update.state == "done" && self.sessions.get(&id).is_some_and(|s| s.role == "host") {
            let kind = if update.direction == "receiving" { "file_to_host" } else { "file_from_host" };
            // Each for itself, so that a small one does not hide in the sum with a big one. Many at once, and those
            // while the server is away, are told as a sum that says how many they are.
            if self.device_token.is_some() && self.file_words.take(Instant::now()) {
                self.send("session.activity", id, json!({"kind": kind, "bytes": update.size}));
            } else {
                let (files, bytes) = self.unreported.entry((id, kind)).or_default();
                (*files, *bytes) = (*files + 1, *bytes + update.size);
            }
        }
        self.emit(Event::File {
            session_id: id,
            transfer_id: update.id,
            direction: update.direction.to_owned(),
            name: update.name,
            size: update.size,
            done: update.done,
            state: update.state.to_owned(),
            error: update.error,
            path: update.path,
        });
    }

    /// Tells the server what files came and went, of one session or of all.
    fn report_files(&mut self, only: Option<Uuid>) {
        let told: Vec<_> = self.unreported.extract_if(|(id, _), _| only.is_none_or(|only| *id == only)).collect();
        for ((id, kind), (files, bytes)) in told {
            let mut word = json!({"kind": kind, "bytes": bytes});
            if files > 1 {
                word["files"] = json!(files);
            }
            self.send("session.activity", id, word);
        }
    }

    fn clipboard_event(&self, id: Uuid, direction: &str, bytes: usize, error: &str) {
        self.emit(Event::Clipboard { session_id: id, direction: direction.to_owned(), bytes, error: error.to_owned() });
    }

    /// The controller's two requests. `direction` is how the answer will be reported.
    fn clipboard_ask(&mut self, id: Uuid, direction: &'static str) {
        let mode = self.config.clipboard.clone();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let allowed = s.role == "controller" && s.state == "connected" && s.grant.capabilities.iter().any(|c| c == "clipboard");
        let Some(rtc) = s.rtc.as_ref().filter(|rtc| allowed && rtc.clipboard.is_some() && !matches!(mode, ClipboardMode::Off)) else {
            return self.clipboard_event(id, direction, 0, "not_allowed");
        };
        if s.clip_wait.is_some() {
            return self.clipboard_event(id, direction, 0, "busy");
        }
        let (message, bytes) = if direction == "sent" {
            match clipboard::read(&mode) {
                Ok(Some(text)) => {
                    let bytes = text.len();
                    (clipboard::Message::Set { text }, bytes)
                }
                Ok(None) => return self.clipboard_event(id, direction, 0, "empty"),
                Err(_) => return self.clipboard_event(id, direction, 0, "failed"),
            }
        } else {
            (clipboard::Message::Get, 0)
        };
        match clipboard::encode(&message) {
            Ok(json) if rtc.send_clipboard(&json) => s.clip_wait = Some((direction, bytes)),
            Ok(_) => self.clipboard_event(id, direction, 0, "failed"),
            Err(code) => self.clipboard_event(id, direction, bytes, code),
        }
    }

    /// A message on the clipboard channel. The host serves `set` and `get`; the controller
    /// takes only the answer to what it asked, so a host cannot push text onto it.
    fn clipboard_message(&mut self, id: Uuid, way: Way, data: &[u8]) {
        let mode = self.config.clipboard.clone();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.state != "connected" || !s.grant.capabilities.iter().any(|c| c == "clipboard") || matches!(mode, ClipboardMode::Off) {
            return;
        }
        let Some(message) = clipboard::decode(data) else {
            if s.role == "host"
                && let Ok(json) = clipboard::encode(&clipboard::Message::Error { code: "too_large".into() })
            {
                s.say_clipboard(way, &json);
            }
            return;
        };
        if s.role == "host" {
            let reply = |s: &Live, message: clipboard::Message| {
                if let Ok(json) = clipboard::encode(&message) {
                    s.say_clipboard(way, &json);
                }
            };
            // At most two a second: a person presses a button, a program does not loop.
            if s.clip_served.is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                return reply(s, clipboard::Message::Error { code: "busy".into() });
            }
            // And not without end: a person does not use the clipboard hundreds of times in one
            // session, a program that watches it does.
            if s.clip_count >= MAX_CLIPBOARD_REQUESTS {
                return reply(s, clipboard::Message::Error { code: "busy".into() });
            }
            s.clip_served = Some(Instant::now());
            s.clip_count += 1;
            match message {
                clipboard::Message::Set { text } => match clipboard::write(&mode, &text) {
                    Ok(()) => {
                        reply(s, clipboard::Message::Ok { bytes: text.len() });
                        self.send("session.activity", id, json!({"kind": "clipboard_to_host", "bytes": text.len()}));
                        self.clipboard_event(id, "written", text.len(), "");
                    }
                    Err(_) => reply(s, clipboard::Message::Error { code: "failed".into() }),
                },
                clipboard::Message::Get => match clipboard::read(&mode) {
                    Ok(Some(text)) => match clipboard::encode(&clipboard::Message::Text { text: text.clone() }) {
                        Ok(json) => {
                            s.say_clipboard(way, &json);
                            self.send("session.activity", id, json!({"kind": "clipboard_from_host", "bytes": text.len()}));
                            self.clipboard_event(id, "read", text.len(), "");
                        }
                        Err(code) => reply(s, clipboard::Message::Error { code: code.into() }),
                    },
                    Ok(None) => reply(s, clipboard::Message::Error { code: "not_text".into() }),
                    Err(_) => reply(s, clipboard::Message::Error { code: "failed".into() }),
                },
                _ => {}
            }
            return;
        }
        // The controller: only the answer to its own open request counts.
        let Some((direction, bytes)) = s.clip_wait.take() else {
            return;
        };
        match (direction, message) {
            ("sent", clipboard::Message::Ok { .. }) => self.clipboard_event(id, "sent", bytes, ""),
            ("received", clipboard::Message::Text { text }) => match clipboard::write(&mode, &text) {
                Ok(()) => self.clipboard_event(id, "received", text.len(), ""),
                Err(_) => self.clipboard_event(id, "received", 0, "failed"),
            },
            (_, clipboard::Message::Error { code }) => {
                let known = ["not_text", "too_large", "busy", "failed"].into_iter().find(|k| *k == code).unwrap_or("failed");
                self.clipboard_event(id, direction, 0, known);
            }
            _ => self.clipboard_event(id, direction, 0, "failed"),
        }
    }

    fn unverified(&mut self, id: Uuid, why: &str) {
        log!("session {id} stopped: {why}");
        self.error("PEER_UNVERIFIED", "Identity could not be verified. Connection stopped.", Some(id));
        self.end(id, "peer_unverified");
    }

    /// The only path of a session, or the last one, failed.
    fn lost(&mut self, id: Uuid) {
        // "connected" or "reconnecting" means the two sides did reach each other.
        if self.sessions.get(&id).is_some_and(|s| matches!(s.state, "connected" | "reconnecting")) {
            self.error("CONNECTION_LOST", "The connection was lost.", Some(id));
            self.end(id, "connection_lost");
        } else {
            self.fail(id, "the connection failed");
        }
    }

    fn fail(&mut self, id: Uuid, why: &str) {
        log!("session {id} failed: {why}");
        self.error("RELAY_UNAVAILABLE", "Could not establish a secure connection.", Some(id));
        self.end(id, "connection_failed");
    }

    /// Stops a session from this side and tells the server why. No detail means a person
    /// pressed Stop.
    fn end(&mut self, id: Uuid, detail: &str) {
        self.report_files(Some(id));
        let payload = if detail.is_empty() { json!({}) } else { json!({"detail": detail}) };
        self.send("session.end", id, payload);
        self.close(id, "ended", if detail.is_empty() { "ended_here" } else { detail });
    }

    /// Stops everything a session holds on this computer: capture, input, both connections.
    fn close(&mut self, id: Uuid, state: &'static str, reason: &str) {
        // Ended by the server or the page: it takes this for a short while more.
        self.report_files(Some(id));
        if let Some(s) = self.sessions.get_mut(&id) {
            s.let_go();
            s.sink = None;
            // Nothing more leaves by either path.
            (s.capture, s.sound, s.paths) = (None, None, None);
            if let Some(mut rtc) = s.rtc.take() {
                rtc.close();
            }
            if std::mem::take(&mut s.plays) {
                self.factory.release_platform_adm();
            }
            s.state = state;
            let _ = &s.user_name;
        }
        self.emit_session(id, reason);
        if let Some(s) = self.sessions.get(&id) {
            log!("session {id} ended as {}: {reason} (route {})", s.role, if s.route.is_empty() { "none" } else { s.route });
        }
        if self.sessions.remove(&id).is_some() {
            // "ended_here" is this side's word for a person's Stop, which is sent as no detail.
            self.closed.note(id, if state == "ended" && reason != "ended_here" { reason } else { "" });
        }
    }
}

/// Keeps which keys and buttons are down. There is an end to it, whatever names a page makes up: one that
/// is down is enough to let go of everything.
fn note_held(held: &mut HashSet<String>, input: InputEvent) {
    let (name, down) = match input {
        InputEvent::Key { code, down } => (code, down),
        InputEvent::Button { button, down, .. } => (format!("{button:?}"), down),
        _ => return,
    };
    if !down {
        held.remove(&name);
    } else if held.len() < 256 {
        held.insert(name);
    }
}

/// The message that says which screens there are, and which one is shared.
fn screens(test_pattern: bool) -> Option<String> {
    let (mut displays, current) = if test_pattern { Default::default() } else { crate::capture::displays() };
    if displays.len() > input::MAX_DISPLAYS {
        displays.clear();
    }
    for display in &mut displays {
        display.name = display.name.chars().filter(|c| !c.is_control()).take(input::MAX_DISPLAY_NAME).collect();
    }
    let current = if displays.is_empty() { String::new() } else { current };
    serde_json::to_string(&input::ScreenNotice::Displays { displays, current }).ok()
}

/// Who this computer is from now on could not be written.
struct NotKept {
    error: anyhow::Error,
    /// The files say again what they said before. Else they may say half of each.
    as_before: bool,
}

/// Why a connection to the server that worked is over.
enum Over {
    /// Its token ran out.
    Token,
    /// The server closed it.
    Closed,
}

/// Proves to the server which computer this is. Its answer holds the token.
async fn sign_in(api: &Api, key: &Key, device_id: Uuid) -> Result<Value> {
    let challenge = api.post("/agent/challenge", json!({}), &Auth::default()).await?;
    let nonce = protocol::decode(challenge["nonce"].as_str().unwrap_or_default())?;
    let proof = json!({"challenge_id": challenge["challenge_id"], "device_id": device_id, "signature": key.sign(&protocol::device_auth_message(device_id, &nonce))?});
    api.post("/agent/auth", proof, &Auth::default())
        .await
        .map_err(|error| if error.status == 401 { anyhow::Error::from(knock::Refused(error)) } else { error.into() })
}

/// Signs the device in, says what it can do, and carries signaling until the connection
/// or the token ends.
#[allow(clippy::too_many_arguments)] // one call site; a struct would only rename the list
async fn connect_once(
    api: &Api,
    server: &str,
    key: &Key,
    device_id: Uuid,
    config: &Config,
    unattended: &Arc<std::sync::atomic::AtomicBool>,
    files_on: &Arc<std::sync::atomic::AtomicBool>,
    (number, internal): (u64, &mpsc::UnboundedSender<Internal>),
    outbox: &Outbox,
    refusals: &mut u32,
) -> Result<Over> {
    let token = sign_in(api, key, device_id).await?;
    // A server before 0.11 does not say it.
    let app_only = token["app_only"].as_bool();
    let token = token["token"].as_str().ok_or_else(|| anyhow!("no token"))?.to_owned();
    // Whatever becomes of the connection: the server takes this computer.
    *refusals = 0;
    let _ = internal.send(Internal::AppOnly(number, app_only));
    let _ = internal.send(Internal::Refused(number, ""));
    let auth = Auth { device_token: Some(token.clone()), access_token: None };
    // The unattended switch is said at once when it changes, not at the next heartbeat:
    // turning it off must not leave a window in which the server still believes it is on.
    // `said` is always the value the server was last told, so a change between two lines
    // here cannot be missed.
    let switch = || (unattended.load(std::sync::atomic::Ordering::Relaxed), files_on.load(std::sync::atomic::Ordering::Relaxed));
    let plain = std::sync::atomic::AtomicBool::new(false);
    let mut said = switch();
    heartbeat(api, config, said, &plain, &auth).await?;

    let address = socket_address(server, "")?;
    let mut request = address.as_str().into_client_request()?;
    request.headers_mut().insert("Authorization", format!("Bearer {token}").parse()?);
    // Only a secure address needs certificates. A plain one on the owner's own network must
    // not fail because this computer has none.
    let trust = if secure_socket(&address) { Some(system_trust()?) } else { None };
    let (socket, _) = tokio_tungstenite::connect_async_tls_with_config(request, None, false, trust).await?;
    let (mut write, mut read) = socket.split();
    let mut outgoing = outbox.open();
    let mut unsent = None;
    let _ = internal.send(Internal::Online(number, Some(token)));
    let heard = |text: &str| {
        if let Ok(envelope) = serde_json::from_str::<wire::Envelope>(text) {
            let _ = internal.send(Internal::Signal(envelope));
        }
    };

    let deadline = tokio::time::sleep(token_life());
    tokio::pin!(deadline);
    let mut beat = tokio::time::interval(HEARTBEAT);
    beat.tick().await;
    let mut watch = tokio::time::interval(Duration::from_secs(1));
    let ended: Result<Over> = async {
        loop {
            tokio::select! {
            _ = &mut deadline => return Ok(Over::Token),
            _ = beat.tick() => {
                said = switch();
                heartbeat(api, config, said, &plain, &auth).await?;
            }
            _ = watch.tick() => {
                if switch() != said {
                    said = switch();
                    heartbeat(api, config, said, &plain, &auth).await?;
                }
            }
            Some(dated) = outgoing.recv() => {
                let text = serde_json::to_string(&dated.1)?;
                if let Err(error) = write.send(Message::text(text)).await {
                    unsent = Some(dated);
                    return Err(error.into());
                }
            }
            message = read.next() => match message {
                Some(Ok(Message::Text(text))) => heard(text.as_str()),
                Some(Ok(Message::Close(_))) | None => return Ok(Over::Closed),
                Some(Ok(_)) => {}
                Some(Err(error)) => return Err(error.into()),
            },
            }
        }
    }
    .await;
    outbox.close(outgoing, unsent);
    // Say goodbye and hear the server out: what it had already sent is not lost, and what
    // comes later it keeps for the next connection.
    if matches!(ended, Ok(Over::Token)) {
        let _ = tokio::time::timeout(GOODBYE, async {
            let _ = write.send(Message::Close(None)).await;
            while let Some(Ok(message)) = read.next().await {
                match message {
                    Message::Text(text) => heard(text.as_str()),
                    Message::Close(_) => break,
                    _ => {}
                }
            }
        })
        .await;
    }
    ended
}

/// Waits for the browser to come back to the loopback address with the code.
async fn wait_for_code(listener: TcpListener, state: &str) -> Result<String, ApiError> {
    let failed = || ApiError::new("SIGN_IN_FAILED", "Sign-in did not finish. Try again.");
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|_| failed())?;
        let mut buffer = vec![0u8; 4096];
        let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer)).await.ok().and_then(Result::ok).unwrap_or(0);
        let head = String::from_utf8_lossy(&buffer[..read]).into_owned();
        let target = head.lines().next().and_then(|line| line.split(' ').nth(1)).unwrap_or_default().to_owned();
        let parsed = url::Url::parse(&format!("http://127.0.0.1{target}")).ok();
        let query: HashMap<String, String> = parsed.as_ref().map(|u| u.query_pairs().into_owned().collect()).unwrap_or_default();
        let ok = parsed.as_ref().is_some_and(|u| u.path() == "/callback")
            && query.get("state").map(String::as_str) == Some(state)
            && query.contains_key("code");
        let (status, title, text) = if ok {
            ("200 OK", "Signed in", "Remvanta is signed in. You can close this tab and go back to the app.")
        } else {
            ("400 Bad Request", "Not signed in", "This page did not come from a sign-in that the Remvanta app started.")
        };
        let body = format!(
            "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title><body style=\"font:16px system-ui;margin:15vh auto;max-width:28rem;padding:0 1rem\"><h1 style=\"font-size:1.5rem\">{title}</h1><p>{text}</p>"
        );
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if ok {
            return Ok(query["code"].clone());
        }
    }
}

/// Whether a session in this state passes files. After a short break of the network, what the
/// other side sent meanwhile can arrive before the news that the connection is back. It comes
/// through the same proven channel and is never sent again, so it counts.
fn files_pass(state: &str, arrived: bool) -> bool {
    state == "connected" || (arrived && state == "reconnecting")
}

#[cfg(test)]
mod tests {
    use super::{files_pass, may_set_unattended, secure_socket, tells_unattended};

    #[test]
    fn what_was_sent_during_a_short_break_of_the_network_counts() {
        assert!(files_pass("connected", false) && files_pass("connected", true));
        assert!(files_pass("reconnecting", true));
        assert!(!files_pass("reconnecting", false), "nothing new is started while the connection is away");
        for state in ["requested", "connecting", "ended"] {
            assert!(!files_pass(state, true) && !files_pass(state, false), "{state}");
        }
    }

    #[test]
    fn only_a_secure_address_needs_the_systems_certificates() {
        assert!(secure_socket("wss://remote.example/ws/v1"));
        assert!(secure_socket("WSS://remote.example/ws/v1"));
        assert!(!secure_socket("ws://192.168.1.20:8080/ws/v1"));
        assert!(!secure_socket("ws"));
    }

    #[test]
    fn a_computer_that_takes_no_requests_does_not_say_that_it_takes_them_with_nobody_there() {
        assert!(tells_unattended(true, true, false));
        assert!(!tells_unattended(true, false, false));
        assert!(!tells_unattended(false, true, false));
        assert!(tells_unattended(true, false, true), "a trial says what the installed version says");
        assert!(!tells_unattended(false, false, true));
    }

    #[test]
    fn nobody_is_here_can_always_be_turned_off_but_on_only_where_the_app_shares() {
        assert!(may_set_unattended(true, true, true));
        assert!(may_set_unattended(false, true, false));
        assert!(!may_set_unattended(false, true, true));
        assert!(!may_set_unattended(true, false, false));
    }
}
