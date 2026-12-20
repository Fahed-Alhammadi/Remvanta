//! The core runs inside the app. This is the pipe between it and the pages: commands go
//! in as the JSON of docs/core-interface.md, events come out the same way.

use std::path::PathBuf;
use std::sync::Mutex;

use remvanta_engine::{AudioMode, ClipboardMode, Command, Config, Engine, Event, InputMode, UpdateConfig};
use tauri::{AppHandle, Emitter, Manager};

use crate::track::Track;
use crate::{hooks, paths, windows};

/// The running core, and what a window that opens later must be told.
pub struct Pipe {
    engine: Mutex<Option<Engine>>,
    track: Mutex<Track>,
}

impl Pipe {
    pub fn new() -> Self {
        Self { engine: Mutex::new(None), track: Mutex::new(Track::default()) }
    }

    pub fn send(&self, command: Command) {
        if let Ok(engine) = self.engine.lock()
            && let Some(engine) = engine.as_ref()
        {
            engine.send(command);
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

fn state_dir(app: &AppHandle) -> Result<PathBuf, String> {
    if let Some(folder) = hooks::dev_option("STATE_DIR") {
        return Ok(folder.into());
    }
    let data = if cfg!(windows) { app.path().local_data_dir() } else { app.path().data_dir() }.map_err(|e| e.to_string())?;
    Ok(paths::state_dir(paths::system(), &data, paths::DEV))
}

fn config(app: &AppHandle) -> Result<Config, String> {
    let state_dir = state_dir(app)?;
    // A test run keeps its files with its state, away from the real Downloads folder.
    let files_dir = match hooks::dev_option("STATE_DIR") {
        Some(folder) => Some(PathBuf::from(folder).join("Received")),
        None => app.path().download_dir().ok().map(|d| paths::received_dir(&d, paths::DEV)),
    };
    let os = os_info::get();
    Ok(Config {
        state_dir,
        platform: paths::system().into(),
        os_version: format!("{} {}", os.os_type(), os.version()),
        app_version: app.package_info().version.to_string(),
        computer_name: gethostname::gethostname().to_string_lossy().into_owned(),
        can_host: true,
        input: InputMode::System,
        clipboard: ClipboardMode::System,
        files_dir,
        test_pattern: false,
        fail_capture: false,
        audio: AudioMode::System,
        audio_playout: true,
        audio_stats: false,
        // The app updates itself with Tauri's updater, not the core's.
        update: None::<UpdateConfig>,
        hardware: None,
    })
}

/// Starts the core. Every event goes to the pages as the Tauri event `core`.
pub fn start(app: &AppHandle) -> Result<(), String> {
    let config = config(app)?;
    let handle = app.clone();
    let events = move |event: Event| {
        let Ok(json) = serde_json::to_string(&event) else { return };
        let actions = handle.state::<Pipe>().track.lock().map(|mut track| track.apply(&json)).unwrap_or_default();
        let _ = handle.emit("core", json);
        if !actions.is_empty() {
            // Windows are made on the app's main thread; the core calls from its own.
            let app = handle.clone();
            let _ = handle.run_on_main_thread(move || windows::perform(&app, actions));
        }
    };
    let engine = Engine::start(config, events, None).map_err(|e| e.to_string())?;
    if let Ok(mut slot) = app.state::<Pipe>().engine.lock() {
        *slot = Some(engine);
    }
    Ok(())
}

/// One command for the core, as JSON.
#[tauri::command]
pub fn core_send(app: AppHandle, pipe: tauri::State<'_, Pipe>, command: String) -> Result<(), String> {
    let command: Command = serde_json::from_str(&command).map_err(|e| format!("not a command: {e}"))?;
    if let Command::Decide { session_id, .. } = &command {
        let actions = pipe.track.lock().map(|mut track| track.decided(&session_id.to_string())).unwrap_or_default();
        windows::perform(&app, actions);
    }
    pipe.send(command);
    Ok(())
}

/// A page is ready to listen. It gets the events that bring it up to date.
#[tauri::command]
pub fn core_ready(pipe: tauri::State<'_, Pipe>) -> Vec<String> {
    pipe.track.lock().map(|track| track.replay()).unwrap_or_default()
}
