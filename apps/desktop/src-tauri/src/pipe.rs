//! The core runs inside the app. This is the pipe between it and the pages: commands go
//! in as the JSON of docs/core-interface.md, events come out the same way.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use remvanta_engine::{AudioMode, ClipboardMode, Command, Config, Engine, Event, InputMode, UpdateConfig};
use tauri::{AppHandle, Emitter, Manager};

use crate::shell::Shell;
use crate::standing::{self, App};
use crate::track::Track;
use crate::updater::Updater;
use crate::{hooks, paths, service, trial, updater, windows};

/// The running core, and what a window that opens later must be told.
#[derive(Default)]
pub struct Pipe {
    core: Mutex<Core>,
    /// Held while the core is started again as another one, which takes a moment.
    turn: Mutex<()>,
    /// Who needs the core to stay the one it is (`hold`).
    holds: Arc<AtomicUsize>,
    track: Mutex<Track>,
    /// What the core last said about this computer. None until it has.
    said: Mutex<Option<App>>,
    /// Who waits for the direct connections this app hands over to the service.
    given: Mutex<Option<std::sync::mpsc::Sender<serde_json::Value>>>,
}

#[derive(Default)]
struct Core {
    engine: Option<Engine>,
    /// Whether it shares this computer. None: none could be started.
    hosts: Option<bool>,
    /// It was stopped for good: the app ends, or starts again after a trial.
    over: bool,
}

/// Said when there is no core to take a command.
pub const NO_CORE: &str = "Remvanta is busy with itself for a moment. Try again in a minute.";

/// The core stays the one it is until this is dropped.
pub struct Held(Arc<AtomicUsize>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Pipe {
    /// Whether anyone is asking for this computer or connected to it.
    pub fn busy(&self) -> bool {
        self.track.lock().map(|track| track.busy()).unwrap_or(true)
    }

    /// Whether there was a core to take it: none runs while a new version is tried.
    pub fn send(&self, command: Command) -> bool {
        if let Ok(core) = self.core.lock()
            && let Some(engine) = core.engine.as_ref()
        {
            engine.send(command);
            return true;
        }
        false
    }

    pub fn banner_gone(&self) -> Vec<crate::track::Action> {
        self.track.lock().map(|track| track.banner_gone()).unwrap_or_default()
    }

    pub fn said(&self) -> Option<App> {
        self.said.lock().ok()?.clone()
    }

    /// The computers that see this one right now.
    pub fn guests(&self) -> Vec<String> {
        self.track.lock().map(|track| track.guests()).unwrap_or_default()
    }

    /// This computer is on a server, or the core has not said yet how it stands.
    pub fn added(&self) -> bool {
        self.said().is_none_or(|said| said.enrolled || said.direct.is_none())
    }

    /// What works on this computer right now: a new version must be able to do the same.
    pub fn needs(&self) -> trial::Needs {
        let said = self.said().unwrap_or_default();
        trial::Needs { online: said.online, listening: said.listening, screen: false }
    }

    /// For work that would lose its way if the core were started again in between. Waits for one
    /// that is being started just now.
    pub fn hold(&self) -> Held {
        let _turn = self.turn.lock();
        self.holds.fetch_add(1, Ordering::SeqCst);
        Held(self.holds.clone())
    }

    /// Starts the core again when it should share this computer and does not, or the other way
    /// round. Never while somebody is connected, and not while something needs the one that runs:
    /// whoever looks comes again.
    pub fn host_as(&self, app: &AppHandle, host: bool) {
        let right = |core: &Core| core.over || core.hosts == Some(host);
        if self.core.lock().map_or(true, |core| right(&core)) {
            return;
        }
        let Ok(_turn) = self.turn.lock() else { return };
        if self.holds.load(Ordering::SeqCst) > 0 || self.busy() {
            return;
        }
        let old = {
            let Ok(mut core) = self.core.lock() else { return };
            if right(&core) {
                return;
            }
            core.hosts = None;
            core.engine.take()
        };
        remvanta_engine::note(if host {
            "this app shares this computer from now on"
        } else {
            "the service shares this computer from now on, not this app"
        });
        if let Some(old) = old {
            if !host {
                // A request to be added that is still out would be nobody's.
                old.send(Command::StopAsking);
            }
            old.shutdown();
        }
        if let Ok(mut said) = self.said.lock() {
            *said = None;
        }
        match begin(app, host) {
            Ok(engine) => self.keep(engine, host),
            // The next look tries it again.
            Err(error) => remvanta_engine::note(&format!("the core could not be started again: {error}")),
        }
    }

    fn keep(&self, engine: Engine, host: bool) {
        let Ok(mut core) = self.core.lock() else { return };
        if core.over {
            drop(core);
            return engine.shutdown();
        }
        (core.engine, core.hosts) = (Some(engine), Some(host));
    }

    /// Whether the core was stopped for good.
    pub fn is_over(&self) -> bool {
        self.core.lock().is_ok_and(|core| core.over)
    }

    pub fn shutdown(&self) {
        let engine = self.core.lock().ok().and_then(|mut core| {
            core.over = true;
            core.engine.take()
        });
        if let Some(engine) = engine {
            engine.shutdown();
        }
    }
}

pub fn state_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(folder) = hooks::dev_option("STATE_DIR") {
        return Ok(folder.into());
    }
    let data = if cfg!(windows) { app.path().local_data_dir() } else { app.path().data_dir() }.map_err(|e| e.to_string())?;
    Ok(paths::state_dir(paths::system(), &data, paths::DEV))
}

/// `host`: this app shares the computer. Where the system service does, with the computer's own
/// identity, the app only shows how it stands.
fn config(app: &AppHandle, state_dir: PathBuf, host: bool) -> Config {
    // A test run keeps its files with its state, away from the real Downloads folder.
    let files_dir = match hooks::dev_option("STATE_DIR") {
        Some(folder) => Some(PathBuf::from(folder).join("Received")),
        None => app.path().download_dir().ok().map(|d| paths::received_dir(&d, paths::DEV)),
    };
    let os = os_info::get();
    Config {
        state_dir,
        platform: paths::system().into(),
        os_version: format!("{} {}", os.os_type(), os.version()),
        app_version: app.package_info().version.to_string(),
        computer_name: gethostname::gethostname().to_string_lossy().into_owned(),
        can_host: host,
        input: InputMode::System,
        // A test run keeps its clipboard in a file, away from the real one.
        clipboard: match hooks::dev_option("CLIPBOARD_FILE") {
            Some(file) => ClipboardMode::File(file.into()),
            None => ClipboardMode::System,
        },
        files_dir,
        files_worker: Some(remvanta_engine::Worker(std::sync::Arc::new(crate::files::Own))),
        // A test run never shows the real screen.
        test_pattern: hooks::dev_option("TEST_PATTERN").is_some(),
        fail_capture: false,
        audio: AudioMode::System,
        audio_playout: false,
        audio_stats: false,
        // The app updates itself with Tauri's updater, not the core's.
        update: None::<UpdateConfig>,
        // A Mac keeps the device key in its Secure Enclave, a Windows PC in its TPM.
        #[cfg(target_os = "macos")]
        hardware: crate::mac::key_store(),
        #[cfg(windows)]
        hardware: crate::tpm::key_store(),
        #[cfg(not(any(target_os = "macos", windows)))]
        hardware: None,
        trial: false,
    }
}

/// Whether this app shares the computer, or the service does. `folder`: the app's own.
fn shares(folder: &Path) -> bool {
    let seen = service::seen();
    standing::app_shares(seen.is_some(), seen.and_then(|seen| seen.status).as_ref(), standing::marked(folder))
}

/// The core of a version that is being tried (`trial.rs`). It says in the trial's folder how
/// it stands, and does nothing else.
pub fn try_out(app: &AppHandle, folder: PathBuf) -> Result<TriedCore, String> {
    // The folder of a trial is in the installed version's own.
    let host = shares(folder.parent().unwrap_or(&folder));
    let config = Config { trial: true, files_dir: None, ..config(app, trial::copied_state(&folder), host) };
    let version = config.app_version.clone();
    let (events, heard) = std::sync::mpsc::channel::<Event>();
    let engine = Engine::start(config, move |event| drop(events.send(event)), None).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut works = trial::Works { version, ..Default::default() };
        while let Ok(event) = heard.recv() {
            match event {
                Event::State { online, .. } => works.online = online,
                // It always follows the state, so now both are known.
                Event::Direct { listening, problem, .. } => {
                    (works.running, works.listening, works.port_taken) = (true, listening, problem == "port_taken");
                }
                _ => continue,
            }
            trial::tell(&folder, &works);
        }
        // The core has ended although nobody stopped it.
        std::process::exit(1);
    });
    Ok(TriedCore { _engine: Mutex::new(engine) })
}

/// Keeps the core of a trial running for as long as the app does.
pub struct TriedCore {
    _engine: Mutex<Engine>,
}

/// The server gave the line with which the system service takes this PC over. An
/// administrator sets the service up with it (the system asks); once the service says the PC
/// is added, the server keeps this app's own entry as an app only, and the app stops sharing.
/// Not on the core's own thread, which must stay free.
fn take_over(app: &AppHandle, line: &str) {
    #[cfg(any(windows, target_os = "linux"))]
    {
        let (app, line) = (app.clone(), line.to_owned());
        std::thread::spawn(move || {
            use crate::service::{system, taken_over};
            let pipe = app.state::<Pipe>();
            // The core that speaks with the service here must live until all is said.
            let _held = pipe.hold();
            let before = system::read_status();
            let said = pipe.said().unwrap_or_default();
            // A PC whose person is asked for each connection stays that way.
            let words = service::take_over_arguments(&line, said.unattended, said.files);
            let done = words.ok_or("The server's line could not be used.".to_owned()).and_then(|words| set_up(&app, false, &words));
            // The PC may have moved to the service although its direct connections did not:
            // that is told.
            if let Ok(Some(message)) | Err(message) = &done {
                let _ = app.emit(
                    "core",
                    serde_json::json!({"event": "error", "code": "SERVICE_SETUP", "message": message, "session_id": null}).to_string(),
                );
            }
            if done.is_err() {
                return;
            }
            // The code lives ten minutes; the administrator may take a while to agree.
            for _ in 0..300 {
                std::thread::sleep(std::time::Duration::from_secs(2));
                if taken_over(before.as_ref(), system::read_status().as_ref(), &said.server) {
                    remvanta_engine::note("the service has taken this PC over; the app stays added and no longer shares it");
                    for command in service::stand_back() {
                        pipe.send(command);
                    }
                    return;
                }
            }
        });
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    let _ = (app, line);
}

/// Sets the system service up, from this very program, and hands it the direct connections
/// this app had, in the one question an administrator is asked. The other computers notice
/// nothing: the app's key signs that the service's key takes its place. `there`: the service
/// is set up already, and its own program is used.
///
/// An error: nothing was set up. A text: the service is there, but why the direct
/// connections did not move. This app keeps them then.
#[cfg(any(windows, target_os = "linux"))]
pub fn set_up(app: &AppHandle, there: bool, words: &str) -> Result<Option<String>, String> {
    let pipe = app.state::<Pipe>();
    let _held = pipe.hold();
    let direct = pipe.said().is_some_and(|said| said.direct == Some(true));
    service::system::converse(there, words, |talk| Ok(if direct { hand_over(app, talk).err() } else { None }))
}

#[cfg(any(windows, target_os = "linux"))]
fn hand_over(app: &AppHandle, talk: &mut crate::service::direct::Talk) -> Result<(), String> {
    use serde_json::json;
    let failed = |why: &str| format!("The service is set up, but the direct connections were not moved to it: {why}");
    let key = talk.ask(&json!({ "cmd": "direct_key" })).map_err(|e| failed(&e))?;
    let key = key["public_key"].as_str().ok_or_else(|| failed("it gave no key."))?.to_owned();
    let pipe = app.state::<Pipe>();
    let (sender, given) = std::sync::mpsc::channel();
    if let Ok(mut slot) = pipe.given.lock() {
        *slot = Some(sender);
    }
    pipe.send(Command::DirectGive { public_key: key });
    let given = given.recv_timeout(std::time::Duration::from_secs(15)).map_err(|_| failed("this app did not give them."))?;
    // Closed here first: both programs want the same port.
    let listening = pipe.said().is_some_and(|said| said.listening);
    if listening {
        pipe.send(Command::DirectHost { enabled: false });
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    match talk.ask(&json!({ "cmd": "direct_take", "given": given })) {
        Ok(_) => {
            // From now on they are the service's, also if it is removed one day.
            pipe.send(Command::DirectHost { enabled: false });
            Ok(())
        }
        Err(error) => {
            if listening {
                pipe.send(Command::DirectHost { enabled: true });
            }
            Err(failed(&error))
        }
    }
}

/// Starts the core. Every event goes to the pages as the Tauri event `core`.
pub fn start(app: &AppHandle) -> Result<(), String> {
    let host = shares(app.state::<Shell>().state_dir());
    let engine = begin(app, host)?;
    app.state::<Pipe>().keep(engine, host);
    Ok(())
}

fn begin(app: &AppHandle, host: bool) -> Result<Engine, String> {
    let config = config(app, app.state::<Shell>().state_dir().to_owned(), host);
    let handle = app.clone();
    let events = move |event: Event| {
        // For the service, and for no page: it holds the password's record.
        if let Event::DirectGiven { given } = &event {
            if let Some(waits) = handle.state::<Pipe>().given.lock().ok().and_then(|mut slot| slot.take()) {
                let _ = waits.send(serde_json::to_value(given).unwrap_or_default());
            }
            return;
        }
        // The person here did not ask for this and can do nothing about it.
        if let Event::Error { code, message, .. } = &event
            && code.starts_with("SIGN_OUT_")
        {
            return remvanta_engine::note(message);
        }
        let Ok(json) = serde_json::to_string(&event) else { return };
        if let Event::Handover { join_line } = &event {
            take_over(&handle, join_line);
        }
        if let Ok(mut said) = handle.state::<Pipe>().said.lock() {
            hear(&mut said, &event);
        }
        let actions = handle.state::<Pipe>().track.lock().map(|mut track| track.apply(&json)).unwrap_or_default();
        let _ = handle.emit("core", json);
        if matches!(event, Event::State { .. } | Event::Session { .. } | Event::Direct { .. }) {
            handle.state::<Shell>().nudge();
        }
        if matches!(event, Event::Session { .. }) && !handle.state::<Pipe>().busy() {
            // The last session ended: a version that waited for that may go in now. Not on
            // this thread, which is the core's own and must be free when the app stops.
            let app = handle.clone();
            std::thread::spawn(move || updater::install_if_alone(&app));
        }
        if !actions.is_empty() {
            // Windows are made on the app's main thread; the core calls from its own.
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || windows::perform(&app, actions));
        }
    };
    Engine::start(config, events, None).map_err(|e| e.to_string())
}

/// Keeps what an event says about this computer.
fn hear(said: &mut Option<App>, event: &Event) {
    match event {
        Event::State { server, enrolled, device_name, signed_in, user, online, unattended, files, asking, refused, .. } => {
            let before = said.take().unwrap_or_default();
            *said = Some(App {
                enrolled: *enrolled,
                name: device_name.clone(),
                server: server.clone(),
                online: *online,
                unattended: *enrolled && *unattended,
                files: *files,
                refused: refused.clone(),
                asking: asking.clone(),
                signed_in: *signed_in,
                user_known: !user.is_null(),
                direct: before.direct,
                listening: before.listening,
            });
        }
        // It always follows a state.
        Event::Direct { enabled, listening, .. } => {
            if let Some(said) = said {
                (said.direct, said.listening) = (Some(*enabled), *listening);
            }
        }
        _ => {}
    }
}

/// What the window may ask of the core. Tests of a development build may ask anything.
fn may_ask(command: &Command, dev: bool) -> bool {
    dev || matches!(
        command,
        Command::State
            | Command::SetServer { .. }
            | Command::ForgetServer
            | Command::AskToJoin { .. }
            | Command::ConfirmAsking { .. }
            | Command::StopAsking
            | Command::Unenroll
            | Command::Handover
            | Command::Decide { .. }
            | Command::End { .. }
            | Command::SetUnattended { .. }
            | Command::SetFiles { .. }
            | Command::SignOut
    )
}

/// One command for the core, as JSON.
#[tauri::command]
pub fn core_send(app: AppHandle, pipe: tauri::State<'_, Pipe>, command: String) -> Result<(), String> {
    let command: Command = serde_json::from_str(&command).map_err(|e| format!("not a command: {e}"))?;
    if !may_ask(&command, paths::DEV) {
        return Err("The window does not ask for this.".into());
    }
    if let Command::Decide { session_id, approve, .. } = &command {
        let actions = pipe.track.lock().map(|mut track| track.decided(&session_id.to_string(), *approve)).unwrap_or_default();
        windows::perform(&app, actions);
    }
    if pipe.send(command) { Ok(()) } else { Err(NO_CORE.into()) }
}

/// A page is ready to listen. It gets the events that bring it up to date.
#[tauri::command]
pub fn core_ready(pipe: tauri::State<'_, Pipe>, updater: tauri::State<'_, Updater>) -> Vec<String> {
    let mut events = pipe.track.lock().map(|track| track.replay()).unwrap_or_default();
    events.push(updater.last());
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_asks_only_for_what_it_shows() {
        let asked = |text: &str| may_ask(&serde_json::from_str(text).expect(text), false);
        let id = "00000000-0000-0000-0000-000000000001";
        for yes in [
            r#"{"cmd":"state"}"#.to_owned(),
            r#"{"cmd":"set_server","url":"https://r.example"}"#.into(),
            r#"{"cmd":"forget_server"}"#.into(),
            r#"{"cmd":"ask_to_join","server":"r.example"}"#.into(),
            r#"{"cmd":"confirm_asking","code":"1"}"#.into(),
            r#"{"cmd":"stop_asking"}"#.into(),
            r#"{"cmd":"unenroll"}"#.into(),
            r#"{"cmd":"handover"}"#.into(),
            format!(r#"{{"cmd":"decide","session_id":"{id}","approve":true}}"#),
            format!(r#"{{"cmd":"end","session_id":"{id}"}}"#),
            r#"{"cmd":"set_unattended","enabled":true}"#.into(),
            r#"{"cmd":"set_files","enabled":true}"#.into(),
            r#"{"cmd":"sign_out"}"#.into(),
        ] {
            assert!(asked(&yes), "{yes}");
        }
        for no in [
            r#"{"cmd":"join","line":"https://r.example#CODE"}"#.to_owned(),
            r#"{"cmd":"sign_in"}"#.into(),
            r#"{"cmd":"devices"}"#.into(),
            r#"{"cmd":"set_hosting","enabled":true}"#.into(),
            format!(r#"{{"cmd":"connect","device_id":"{id}","capabilities":["view"]}}"#),
            r#"{"cmd":"direct_host","enabled":true}"#.into(),
            r#"{"cmd":"direct_password","password":"meadow-lamp-river"}"#.into(),
            r#"{"cmd":"direct_give","public_key":"x"}"#.into(),
            r#"{"cmd":"shutdown"}"#.into(),
        ] {
            assert!(!asked(&no), "{no}");
            assert!(may_ask(&serde_json::from_str(&no).expect(&no), true), "a test may: {no}");
        }
    }

    #[test]
    fn a_core_that_was_stopped_for_good_is_not_started_again() {
        let pipe = Pipe::default();
        assert!(!pipe.is_over() && !pipe.send(Command::State));
        assert!(pipe.added(), "nothing is known yet");
        pipe.shutdown();
        assert!(pipe.is_over());
        let (one, other) = (pipe.hold(), pipe.hold());
        drop(one);
        assert_eq!(pipe.holds.load(Ordering::SeqCst), 1);
        drop(other);
        assert_eq!(pipe.holds.load(Ordering::SeqCst), 0);
    }
}
