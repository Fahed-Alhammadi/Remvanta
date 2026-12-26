//! The core runs inside the app. This is the pipe between it and the pages: commands go
//! in as the JSON of docs/core-interface.md, events come out the same way.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use remvanta_engine::{AudioMode, ClipboardMode, Command, Config, Engine, Event, InputMode, UpdateConfig};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::frames::Frames;
use crate::shell::Shell;
use crate::track::Track;
use crate::tray::{self, Tray};
use crate::updater::Updater;
use crate::{hooks, paths, trial, updater, windows};

/// The running core, and what a window that opens later must be told.
pub struct Pipe {
    engine: Mutex<Option<Engine>>,
    track: Mutex<Track>,
    /// What the core last said about this computer: added, connected to the server, taking requests.
    /// None until it has.
    reach: Mutex<Option<(bool, bool, bool)>>,
    /// The server this computer is added to, as the core last said it.
    server: Mutex<String>,
    /// Who waits for the direct connections this app hands over to the service.
    given: Mutex<Option<std::sync::mpsc::Sender<serde_json::Value>>>,
    /// Others can reach this app by the computer's address right now.
    listening: std::sync::atomic::AtomicBool,
    /// The core has said how its direct connections stand.
    direct_known: std::sync::atomic::AtomicBool,
}

impl Pipe {
    pub fn new() -> Self {
        Self {
            engine: Mutex::new(None),
            track: Mutex::new(Track::default()),
            reach: Mutex::new(None),
            server: Mutex::new(String::new()),
            given: Mutex::new(None),
            listening: false.into(),
            direct_known: false.into(),
        }
    }

    /// Whether anyone is asking for this computer or connected to or from it.
    pub fn busy(&self) -> bool {
        self.track.lock().map(|track| track.busy()).unwrap_or(true)
    }

    /// Whether there was a core to take it: none runs while a new version is tried.
    pub fn send(&self, command: Command) -> bool {
        if let Ok(engine) = self.engine.lock()
            && let Some(engine) = engine.as_ref()
        {
            engine.send(command);
            return true;
        }
        false
    }

    /// The window of a session this computer controls was closed.
    pub fn banner_gone(&self) -> Vec<crate::track::Action> {
        self.track.lock().map(|track| track.banner_gone()).unwrap_or_default()
    }

    pub fn closed(&self, session_id: &str) {
        if let Ok(mut track) = self.track.lock() {
            track.closed(session_id);
        }
    }

    /// This computer is on a server, or the core has not said yet how it stands.
    pub fn added(&self) -> bool {
        let known = self.direct_known.load(std::sync::atomic::Ordering::Relaxed);
        !known || self.reach.lock().is_ok_and(|reach| reach.is_none_or(|(enrolled, ..)| enrolled))
    }

    /// What works on this computer right now: a new version must be able to do the same.
    pub fn needs(&self) -> trial::Needs {
        trial::Needs {
            online: self.reach.lock().is_ok_and(|reach| reach.is_some_and(|(_, online, _)| online)),
            listening: self.listening.load(std::sync::atomic::Ordering::Relaxed),
            screen: false,
        }
    }

    pub fn shutdown(&self) {
        if let Ok(mut engine) = self.engine.lock()
            && let Some(engine) = engine.take()
        {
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

fn config(app: &AppHandle, state_dir: PathBuf) -> Config {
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
        // Where the system service is set up it is the host, with the computer's own
        // identity. The app then only connects to other computers.
        can_host: !crate::service::installed(),
        input: InputMode::System,
        // A test run keeps its clipboard in a file, away from the real one.
        clipboard: match hooks::dev_option("CLIPBOARD_FILE") {
            Some(file) => ClipboardMode::File(file.into()),
            None => ClipboardMode::System,
        },
        files_dir,
        files_worker: Some(remvanta_engine::Worker(std::sync::Arc::new(crate::files::Own))),
        test_pattern: false,
        fail_capture: false,
        audio: AudioMode::System,
        audio_playout: true,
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

/// The core of a version that is being tried (`trial.rs`). It says in the trial's folder how
/// it stands, and does nothing else.
pub fn try_out(app: &AppHandle, folder: PathBuf) -> Result<TriedCore, String> {
    let config = Config { trial: true, files_dir: None, ..config(app, trial::copied_state(&folder)) };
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
            let before = system::read_status();
            let server = app.state::<Pipe>().server.lock().map(|known| known.clone()).unwrap_or_default();
            // A PC whose person is asked for each connection stays that way.
            let words = crate::service::take_over_arguments(&line, app.state::<Shell>().is_unattended(), app.state::<Shell>().has_files());
            let done = words.ok_or("The server's line could not be used.".to_owned()).and_then(|words| set_up(&app, false, &words));
            // The PC may have moved to the service although its direct connections did not:
            // that is told, and the page offers to move them again.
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
                if taken_over(before.as_ref(), system::read_status().as_ref(), &server) {
                    remvanta_engine::note("the service has taken this PC over; the app stays added and no longer shares it");
                    for command in crate::service::stand_back() {
                        app.state::<Pipe>().send(command);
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
/// connections did not move. This app keeps them then, and the page offers to try again.
#[cfg(any(windows, target_os = "linux"))]
pub fn set_up(app: &AppHandle, there: bool, words: &str) -> Result<Option<String>, String> {
    let direct = app.state::<Shell>().is_direct();
    crate::service::system::converse(there, words, |talk| Ok(if direct { hand_over(app, talk).err() } else { None }))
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
    let listening = pipe.listening.load(std::sync::atomic::Ordering::Relaxed);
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
    let config = config(app, state_dir(app)?);
    let handle = app.clone();
    let events = move |event: Event| {
        // For the service, and for no page: it holds the password's record.
        if let Event::DirectGiven { given } = &event {
            if let Some(waits) = handle.state::<Pipe>().given.lock().ok().and_then(|mut slot| slot.take()) {
                let _ = waits.send(serde_json::to_value(given).unwrap_or_default());
            }
            return;
        }
        let Ok(json) = serde_json::to_string(&event) else { return };
        match &event {
            Event::SignInUrl { url } => open_sign_in(&handle, url),
            Event::Handover { join_line } => take_over(&handle, join_line),
            Event::State { enrolled, online, hosting, unattended, files, server, .. } => {
                if let Ok(mut known) = handle.state::<Pipe>().server.lock() {
                    known.clone_from(server);
                }
                handle.state::<Shell>().on_server(*enrolled, *enrolled && *unattended, *files);
                if let Ok(mut known) = handle.state::<Pipe>().reach.lock() {
                    *known = Some((*enrolled, *online, *hosting));
                }
            }
            Event::Direct { enabled, listening, .. } => {
                handle.state::<Shell>().directly(*enabled);
                handle.state::<Pipe>().listening.store(*listening, std::sync::atomic::Ordering::Relaxed);
                handle.state::<Pipe>().direct_known.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            _ => {}
        }
        let actions = handle.state::<Pipe>().track.lock().map(|mut track| track.apply(&json)).unwrap_or_default();
        let _ = handle.emit("core", json);
        if matches!(event, Event::State { .. } | Event::Session { .. } | Event::Direct { .. }) {
            let pipe = handle.state::<Pipe>();
            let (enrolled, online, hosting) = pipe.reach.lock().ok().and_then(|known| *known).unwrap_or((false, false, true));
            let shared = pipe.track.lock().map(|track| track.shared()).unwrap_or_default();
            // Not from this thread: changing the tray waits for the app's main thread, and
            // when the app stops the main thread waits for this one.
            let direct = pipe.listening.load(std::sync::atomic::Ordering::Relaxed);
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || {
                if let Some(tray) = app.try_state::<Tray>() {
                    tray.say(tray::status(enrolled, online, hosting, direct, shared));
                }
            });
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
    let pictures = app.clone();
    let frames: remvanta_engine::FrameSink =
        Arc::new(move |session_id, frame| pictures.state::<Frames>().take(&session_id.to_string(), frame));
    let engine = Engine::start(config, events, Some(frames)).map_err(|e| e.to_string())?;
    if let Ok(mut slot) = app.state::<Pipe>().engine.lock() {
        *slot = Some(engine);
    }
    Ok(())
}

/// One command for the core, as JSON.
#[tauri::command]
pub fn core_send(app: AppHandle, pipe: tauri::State<'_, Pipe>, command: String) -> Result<(), String> {
    let command: Command = serde_json::from_str(&command).map_err(|e| format!("not a command: {e}"))?;
    if let Command::Decide { session_id, approve, .. } = &command {
        let actions = pipe.track.lock().map(|mut track| track.decided(&session_id.to_string(), *approve)).unwrap_or_default();
        windows::perform(&app, actions);
    }
    if pipe.send(command) { Ok(()) } else { Err("A new version is being checked. Try again in a minute.".into()) }
}

/// A page is ready to listen. It gets the events that bring it up to date.
#[tauri::command]
pub fn core_ready(pipe: tauri::State<'_, Pipe>, updater: tauri::State<'_, Updater>) -> Vec<String> {
    let mut events = pipe.track.lock().map(|track| track.replay()).unwrap_or_default();
    events.push(updater.last());
    events
}

/// The sign-in page of the person's server opens in their own browser: the app never sees
/// the password. (A test run writes the address to a file instead.)
fn open_sign_in(app: &AppHandle, url: &str) {
    if let Some(file) = hooks::dev_option("SIGN_IN_FILE") {
        let _ = std::fs::write(file, url);
        return;
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    if let Err(error) = app.opener().open_url(url, None::<&str>) {
        eprintln!("remvanta: the browser could not be opened: {error}");
    }
}

/// Lets the person choose one file to send. None when they close the dialog.
#[tauri::command]
pub async fn pick_file(app: AppHandle) -> Option<String> {
    if let Some(file) = hooks::dev_option("SEND_FILE") {
        return Some(file);
    }
    let chosen = app.dialog().file().blocking_pick_file()?;
    chosen.into_path().ok().map(|path| path.to_string_lossy().into_owned())
}
