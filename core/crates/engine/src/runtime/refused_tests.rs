//! A computer that its server refuses: what the app is told, and how it asks to be added again.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc::Receiver},
};

use remvanta_protocol::DeviceKey;

use super::*;
use crate::testserver::{Answer, TestServer};

/// The server of these tests. A test changes it while the core runs.
struct Script {
    /// What it says to a sign-in: a code, or empty to let the computer in.
    refuses: &'static str,
    /// Lets this computer in, whatever `refuses` says.
    knows: Option<Uuid>,
    /// What it says to a request to be added that is out.
    says: &'static str,
    signing_key: &'static str,
    /// The device it makes of a request it accepts.
    gives: Uuid,
}

fn server(script: &Arc<Mutex<Script>>) -> TestServer {
    let script = script.clone();
    let request = Uuid::new_v4();
    let once = Mutex::new(std::collections::HashSet::new());
    TestServer::start(move |path, body| {
        let script = script.lock().unwrap();
        match path.trim_start_matches("/api/v1") {
            "/server/info" => {
                Answer::ok(json!({"name": "Remvanta", "version": "dev", "organization": "Home", "signing_key": script.signing_key}))
            }
            "/agent/challenge" => Answer::ok(json!({"challenge_id": Uuid::new_v4(), "nonce": protocol::encode(&[7; 32])})),
            "/agent/auth" => {
                let known = script.knows.is_some_and(|id| body["device_id"] == json!(id));
                if known || script.refuses.is_empty() {
                    return Answer::ok(json!({"token": "a-token"}));
                }
                Answer::error(401, script.refuses)
            }
            "/agent/heartbeat" => Answer::ok(json!({})),
            "/agent/join" => Answer::ok(json!({"id": request, "nonce": protocol::encode(&[9; 32])})),
            path if path == format!("/agent/join/{request}") => {
                // As the real one: a secret it hears for the first time was accepted by nobody yet.
                let first = once.lock().unwrap().insert(body["secret"].to_string());
                let state = if first { "waiting" } else { script.says };
                Answer::ok(json!({"state": state, "device": {"id": script.gives, "name": "Office PC"}}))
            }
            _ => Answer::error(404, "NOT_FOUND"),
        }
    })
}

struct Running {
    engine: Engine,
    events: Receiver<Event>,
}

/// What a `state` says that matters here.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    device: Option<Uuid>,
    server: String,
    refused: String,
    asking: Option<String>,
    unattended: bool,
}

impl Running {
    fn start(dir: &Path) -> Running {
        let config = Config {
            state_dir: dir.to_owned(),
            platform: "linux".into(),
            os_version: "test".into(),
            app_version: "0.0.0".into(),
            computer_name: "Office PC".into(),
            can_host: true,
            input: InputMode::Off,
            clipboard: ClipboardMode::Off,
            files_dir: None,
            files_worker: None,
            test_pattern: true,
            fail_capture: false,
            audio: AudioMode::Off,
            audio_playout: false,
            audio_stats: false,
            update: None,
            hardware: None,
            trial: false,
        };
        let (tell, events) = std::sync::mpsc::channel();
        let tell = Mutex::new(tell);
        let engine = Engine::start(config, move |event| drop(tell.lock().unwrap().send(event)), None).unwrap();
        Running { engine, events }
    }

    /// Waits until a `state` or an `error` fits.
    fn until<T>(&self, what: &str, mut fits: impl FnMut(Result<Seen, String>) -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let event = self.events.recv_timeout(left).unwrap_or_else(|_| panic!("timed out waiting for {what}"));
            let seen = match event {
                Event::State { enrolled, device_id, server, refused, asking, unattended, .. } => {
                    Ok(Seen { device: device_id.filter(|_| enrolled), server, refused, asking: asking.map(|a| a.code), unattended })
                }
                Event::Error { code, .. } => Err(code),
                _ => continue,
            };
            if let Some(found) = fits(seen) {
                return found;
            }
        }
    }

    fn refused(&self, word: &str) -> Seen {
        self.until(word, |seen| seen.ok().filter(|seen| seen.refused == word))
    }

    fn failed(&self, code: &str) {
        self.until(code, |seen| (seen.err()? == code).then_some(()));
    }

    fn ask(&self, server: &str) {
        self.engine.send(Command::AskToJoin { server: server.into(), name: String::new(), unattended: true, request: String::new() });
    }

    fn code(&self) -> (String, Seen) {
        self.until("the code", |seen| {
            let seen = seen.expect("no error");
            Some((seen.asking.clone().filter(|code| !code.is_empty())?, seen))
        })
    }
}

/// A computer that was added to this server.
struct Added {
    dir: PathBuf,
    device: Uuid,
    script: Arc<Mutex<Script>>,
    server: TestServer,
}

impl Added {
    fn new(refuses: &'static str) -> Added {
        let dir = std::env::temp_dir().join(format!("remvanta-refused-{}", Uuid::new_v4()));
        let device = Uuid::new_v4();
        let script = Script { refuses, knows: None, says: "waiting", signing_key: "b2xk", gives: Uuid::new_v4() };
        let script = Arc::new(Mutex::new(script));
        let server = server(&script);
        let store = Store::open(&dir).unwrap();
        store.save_key(&DeviceKey::generate().unwrap()).unwrap();
        let identity = Identity {
            server: server.address.clone(),
            organization: "Home".into(),
            signing_key: "b2xk".into(),
            device_id: Some(device),
            device_name: "Office PC".into(),
            unattended: false,
            no_files: true,
        };
        store.save_identity(&identity).unwrap();
        Added { dir, device, script, server }
    }

    fn change(&self, change: impl FnOnce(&mut Script)) {
        change(&mut self.script.lock().unwrap());
    }

    /// Who this computer is, as it is kept: the identity and the key.
    fn kept(&self) -> (Vec<u8>, Vec<u8>) {
        let store = Store::open(&self.dir).unwrap();
        (store.read("identity.json").unwrap(), store.read("device.key").unwrap())
    }

    fn sign_ins(&self) -> usize {
        self.server.asked().iter().filter(|path| path.ends_with("/agent/auth")).count()
    }
}

impl Drop for Added {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_removed_computer_says_so_at_once_and_until_a_sign_in_works() {
    let added = Added::new("DEVICE_REMOVED");
    let core = Running::start(&added.dir);
    let seen = core.refused("removed");
    assert_eq!((seen.device, seen.server), (Some(added.device), added.server.address.clone()), "nothing is forgotten");
    // The server was restored from a backup, and knows it again.
    added.change(|script| script.refuses = "");
    core.refused("");
}

#[test]
fn any_other_refusal_counts_when_it_came_three_times() {
    let added = Added::new("UNAUTHENTICATED");
    let core = Running::start(&added.dir);
    core.refused("unknown");
    assert_eq!(added.sign_ins(), 3);
}

#[test]
fn a_computer_that_is_not_refused_cannot_ask_again() {
    let added = Added::new("");
    let before = added.kept();
    let core = Running::start(&added.dir);
    core.ask(&added.server.address);
    core.failed("ALREADY_ADDED");
    assert_eq!(added.kept(), before);
}

#[test]
fn a_refused_computer_stays_what_it_is_when_its_request_is_rejected() {
    let added = Added::new("DEVICE_REMOVED");
    let before = added.kept();
    let core = Running::start(&added.dir);
    core.refused("removed");
    core.ask(&added.server.address);
    let (_, seen) = core.code();
    assert_eq!((seen.device, seen.refused.as_str()), (Some(added.device), "removed"));
    assert_eq!(added.kept(), before);
    added.change(|script| script.says = "rejected");
    core.failed("JOIN_REJECTED");
    let seen = core.until("the end of it", |seen| seen.ok().filter(|seen| seen.asking.is_none()));
    assert_eq!((seen.device, seen.server, seen.refused.as_str()), (Some(added.device), added.server.address.clone(), "removed"));
    assert_eq!(added.kept(), before);
}

#[test]
fn a_refused_computer_that_is_accepted_again_is_a_new_one() {
    let added = Added::new("DEVICE_REMOVED");
    let (_, old_key) = added.kept();
    // The same address, and a server that was set up anew: its key is another one.
    added.change(|script| {
        script.signing_key = "bmV3";
        script.says = "accepted";
        script.knows = Some(script.gives);
    });
    let new = added.script.lock().unwrap().gives;
    let core = Running::start(&added.dir);
    core.refused("removed");
    core.ask(&added.server.address);
    let seen = core.until("the yes", |seen| seen.expect("no error").into_new(added.device));
    assert_eq!((seen.device, seen.refused.as_str(), seen.asking, seen.unattended), (Some(new), "", None, true));
    core.engine.shutdown();
    let identity = Store::open(&added.dir).unwrap().identity();
    assert_eq!((identity.device_id, identity.signing_key.as_str()), (Some(new), "bmV3"));
    assert!(identity.no_files, "a switch that belongs to this computer and not to the enrollment stays");
    assert_ne!(added.kept().1, old_key);
    assert!(!added.server.asked().iter().any(|path| path.ends_with("/leave")));
}

#[test]
fn a_refused_computer_may_move_to_another_server() {
    let (old, new) = (Added::new("DEVICE_REMOVED"), Added::new(""));
    new.change(|script| script.says = "accepted");
    Store::open(&old.dir).unwrap().save_refresh_token(Some("for the old server")).unwrap();
    let core = Running::start(&old.dir);
    core.refused("removed");
    core.ask(&new.server.address);
    let seen = core.until("the yes", |seen| seen.ok().and_then(|seen| seen.into_new(old.device)));
    assert_eq!(seen.server, new.server.address);
    core.engine.shutdown();
    assert!(Store::open(&old.dir).unwrap().refresh_token().is_none(), "the sign-in belongs to the old server");
}

#[test]
fn a_request_of_a_refused_computer_goes_on_after_a_new_start() {
    let added = Added::new("DEVICE_REMOVED");
    let core = Running::start(&added.dir);
    core.refused("removed");
    core.ask(&added.server.address);
    let (code, _) = core.code();
    core.engine.shutdown();
    let core = Running::start(&added.dir);
    assert_eq!(core.code().0, code);
    added.change(|script| script.says = "accepted");
    core.until("the yes", |seen| seen.expect("no error").into_new(added.device));
}

impl Seen {
    /// This state, when the computer is added as another one than before.
    fn into_new(self, before: Uuid) -> Option<Seen> {
        self.device.is_some_and(|device| device != before).then_some(self)
    }
}
