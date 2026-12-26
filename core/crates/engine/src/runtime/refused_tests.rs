//! A computer that its server refuses: what the app is told, and how it asks to be added again.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, mpsc::Receiver},
};

use remvanta_protocol::DeviceKey;

use super::*;
use crate::{
    devkey::{Hardware, tests::Fake},
    testserver::{Answer, TestServer},
};

/// The server of these tests. A test changes it while the core runs.
struct Script {
    /// What it says to a sign-in: a code, or empty to let the computer in.
    refuses: &'static str,
    /// Lets this computer in, whatever `refuses` says.
    knows: Option<Uuid>,
    /// What it says to a request to be added that is out.
    says: &'static str,
    signing_key: &'static str,
    /// Keeps every computer but the one it makes itself only as an app.
    app_only: bool,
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
                    let mut answer = json!({"token": "a-token"});
                    // An older server does not know the word.
                    if script.app_only {
                        answer["app_only"] = json!(body["device_id"] != json!(script.gives));
                    }
                    return Answer::ok(answer);
                }
                Answer::error(401, script.refuses)
            }
            "/agent/heartbeat" => Answer::ok(json!({})),
            "/agent/join" => Answer::ok(json!({"id": request, "nonce": protocol::encode(&[9; 32])})),
            path if path == format!("/agent/join/{request}/leave") => Answer::ok(Value::Null),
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
    app_only: bool,
    asking: Option<String>,
    unattended: bool,
}

fn config(dir: &Path, hardware: Option<Hardware>) -> Config {
    Config {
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
        hardware,
        trial: false,
    }
}

impl Running {
    fn start(dir: &Path) -> Running {
        Running::with(config(dir, None))
    }

    fn with(config: Config) -> Running {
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
                Event::State { enrolled, device_id, server, refused, app_only, asking, unattended, .. } => {
                    let asking = asking.map(|a| a.code);
                    Ok(Seen { device: device_id.filter(|_| enrolled), server, refused, app_only, asking, unattended })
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
        let script = Script { refuses, knows: None, says: "waiting", signing_key: "b2xk", app_only: false, gives: Uuid::new_v4() };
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

    /// Waits until the server heard that a request is taken back.
    fn left(&self) {
        let end = Instant::now() + Duration::from_secs(15);
        while !self.server.asked().iter().any(|path| path.ends_with("/leave")) {
            assert!(Instant::now() < end, "the server was not told");
            std::thread::sleep(Duration::from_millis(50));
        }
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

#[test]
fn an_accepted_computer_that_cannot_write_it_down_stays_what_it_was() {
    // The new key, who this computer is, and the note of the yes.
    for file in ["device.key", "identity.json", "asking.json"] {
        let added = Added::new("DEVICE_REMOVED");
        let store = Store::open(&added.dir).unwrap();
        store.save_refresh_token(Some("for this server")).unwrap();
        let before = added.kept();
        let core = Running::start(&added.dir);
        core.refused("removed");
        core.ask(&added.server.address);
        core.code();
        // Nothing can be written over a folder.
        std::fs::create_dir(added.dir.join(format!(".{file}.tmp"))).unwrap();
        added.change(|script| script.says = "accepted");
        core.failed("STORE");
        let seen = core.until("the end of it", |seen| seen.ok().filter(|seen| seen.asking.is_none()));
        assert_eq!((seen.device, seen.server, seen.refused.as_str()), (Some(added.device), added.server.address.clone(), "removed"));
        added.left();
        core.engine.shutdown();
        assert_eq!(added.kept(), before, "{file}");
        assert!(store.refresh_token().is_some(), "{file}");
        assert!(store.read("asking.json").is_none(), "{file}");
    }
}

/// Where the old key is and where the new one goes.
#[derive(Debug, Clone, Copy)]
enum Keys {
    Files,
    Hardware,
    IntoHardware,
    OutOfHardware,
}

/// Takes a yes over and stops at every step on the way: from each of these states the next start gives
/// the old enrollment or the new one, whole, and without the server's help.
fn stopped_at_each_step(keys: Keys) {
    let added = Added::new("DEVICE_REMOVED");
    // The same address, set up anew: every step is taken, also the end of the person's sign-in.
    added.change(|script| {
        script.signing_key = "bmV3";
        script.says = "accepted";
        script.knows = Some(script.gives);
    });
    let new = added.script.lock().unwrap().gives;
    let fake = Arc::new(Fake::default());
    let hardware = move |fake: Arc<Fake>| {
        let hardware = Hardware(fake);
        match keys {
            Keys::Files => None,
            Keys::OutOfHardware => Some(hardware.read_only()),
            Keys::Hardware | Keys::IntoHardware => Some(hardware),
        }
    };
    let mut store = Store::open(&added.dir).unwrap();
    if matches!(keys, Keys::Hardware | Keys::OutOfHardware) {
        Key::generate(Some(&Hardware(fake.clone()))).unwrap().save(&store).unwrap();
    }
    store.save_refresh_token(Some("for the old server")).unwrap();
    store
        .save_pins(&HashMap::from([(
            Uuid::new_v4(),
            Pin { public_key: String::new(), name: String::new(), verified: true, hosted: false },
        )]))
        .unwrap();
    let old_key = Key::load(&store, hardware(fake.clone()).as_ref()).unwrap().public_key();

    let steps = Arc::new(Mutex::new(Vec::new()));
    let (folder, noted, state) = (added.dir.clone(), steps.clone(), fake.clone());
    store.after = Some(Box::new(move || {
        let files = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap().path()).filter(|path| path.is_file());
        let files: Vec<_> = files.map(|path| (path.file_name().unwrap().to_owned(), std::fs::read(&path).unwrap())).collect();
        noted.lock().unwrap().push((files, state.copy()));
    }));
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let new_key = runtime.block_on(async {
        let mut core = Core::new(config(&added.dir, hardware(fake.clone())), store, Arc::new(|_| {}), None);
        let mut news = core.internal_rx.take().unwrap();
        core.start_connector();
        let all = async {
            while core.refused.is_empty() {
                let event = news.recv().await.unwrap();
                core.internal(event).await;
            }
            core.ask_to_join(&added.server.address, "", true, String::new());
            while core.identity.device_id != Some(new) {
                let event = news.recv().await.unwrap();
                core.internal(event).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), all).await.expect("the yes");
        core.connector.take().unwrap().abort();
        core.key.clone().unwrap().public_key()
    });
    if matches!(keys, Keys::Hardware) {
        use crate::devkey::KeyStore as _;
        assert!(fake.public_key(&[0]).is_none(), "the old key is gone in the end");
    }

    let steps = std::mem::take(&mut *steps.lock().unwrap());
    let (mut olds, mut news) = (0, 0);
    for (step, (files, fake)) in steps.into_iter().enumerate() {
        let dir = added.dir.join(format!("step-{step}"));
        let store = Store::open(&dir).unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        // The next start is a day later: no server knows the request any more.
        if let Some(asking) = store.read("asking.json") {
            let mut asking: Value = serde_json::from_slice(&asking).unwrap();
            asking["since"] = json!(0);
            store.write("asking.json", asking.to_string().as_bytes()).unwrap();
        }
        let hardware = hardware(Arc::new(fake));
        let core = Running::with(config(&dir, hardware.clone()));
        let seen = core.until("the start", |seen| Some(seen.expect("no error")));
        core.engine.shutdown();
        assert_eq!(seen.asking, None, "{keys:?}, step {step}");
        let key = Key::load(&store, hardware.as_ref()).unwrap_or_else(|| panic!("{keys:?}, step {step}: no key"));
        assert!(key.sign(b"hello").is_ok(), "{keys:?}, step {step}");
        let identity = store.identity();
        let whole = (identity.device_id, identity.signing_key.as_str(), identity.unattended, key.public_key());
        assert!(identity.no_files);
        assert!(store.read("asking.json").is_none(), "{keys:?}, step {step}");
        if seen.device == Some(added.device) {
            assert_eq!(whole, (Some(added.device), "b2xk", false, old_key.clone()), "{keys:?}, step {step}");
            assert!(store.refresh_token().is_some() && store.pins().len() == 1, "{keys:?}, step {step}");
            assert_eq!(news, 0, "{keys:?}, step {step}: the old one came back");
            olds += 1;
        } else {
            assert_eq!(whole, (Some(new), "bmV3", true, new_key.clone()), "{keys:?}, step {step}");
            assert!(store.refresh_token().is_none() && store.pins().is_empty(), "{keys:?}, step {step}");
            news += 1;
        }
    }
    // The request itself, and then: the yes, the key, the sign-in, the identity, the pins, the request's end.
    assert!(olds >= 1 && news >= 6, "{keys:?}: {olds} and {news}");
}

#[test]
fn a_stop_while_a_yes_is_taken_over_leaves_a_whole_enrollment() {
    stopped_at_each_step(Keys::Files);
}

#[test]
fn a_stop_leaves_a_whole_enrollment_with_keys_in_hardware() {
    stopped_at_each_step(Keys::Hardware);
}

#[test]
fn a_stop_leaves_a_whole_enrollment_when_the_key_changes_its_place() {
    stopped_at_each_step(Keys::IntoHardware);
    stopped_at_each_step(Keys::OutOfHardware);
}

#[test]
fn leaving_the_server_takes_an_open_request_back() {
    let other = Added::new("");
    let leaves = [Command::Unenroll, Command::ForgetServer, Command::SetServer { url: other.server.address.clone() }];
    for leave in leaves {
        let what = format!("{leave:?}");
        let added = Added::new("DEVICE_REMOVED");
        let core = Running::start(&added.dir);
        core.refused("removed");
        core.ask(&added.server.address);
        core.code();
        core.engine.send(leave);
        core.until(&what, |seen| seen.expect("no error").device.is_none().then_some(()));
        added.change(|script| script.says = "accepted");
        added.left();
        core.engine.send(Command::State);
        core.engine.shutdown();
        let last = core.events.try_iter().filter_map(|event| match event {
            Event::State { enrolled, asking, .. } => Some((enrolled, asking)),
            _ => None,
        });
        assert_eq!(last.last(), Some((false, None)), "{what}");
        let store = Store::open(&added.dir).unwrap();
        assert!(store.identity().device_id.is_none() && store.read("asking.json").is_none(), "{what}");
    }
}

#[test]
fn a_computer_the_server_keeps_only_as_an_app_says_so_and_may_ask_again() {
    let added = Added::new("");
    added.change(|script| script.app_only = true);
    let core = Running::start(&added.dir);
    let seen = core.until("app_only", |seen| seen.ok().filter(|seen| seen.app_only));
    assert_eq!((seen.device, seen.refused.as_str()), (Some(added.device), ""));
    // The server is away, or older again by now: only a sign-in that works says something else.
    added.change(|script| script.refuses = "DEVICE_REMOVED");
    assert!(core.refused("removed").app_only);
    added.change(|script| script.refuses = "");
    core.refused("");
    core.ask(&added.server.address);
    let (_, seen) = core.code();
    assert_eq!((seen.device, seen.app_only), (Some(added.device), true));
    added.change(|script| script.says = "accepted");
    let seen = core.until("the yes", |seen| seen.expect("no error").into_new(added.device));
    assert!(!seen.app_only);
}
