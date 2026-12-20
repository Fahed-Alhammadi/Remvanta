//! What the pages ask of the app itself (not of the core): its version and switches, a
//! page of the outside world, the log file.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

use crate::settings::{self, Settings};
use crate::{autostart, links, paths};

pub struct Shell {
    state_dir: PathBuf,
    settings: Mutex<Settings>,
    /// Whether this computer is added to a server, as the core last said.
    enrolled: Mutex<bool>,
    /// Whether people may use this computer when nobody is at it, as the core last said.
    unattended: Mutex<bool>,
}

impl Shell {
    pub fn new(state_dir: PathBuf) -> Self {
        let settings = settings::load(&state_dir);
        Shell { state_dir, settings: Mutex::new(settings), enrolled: Mutex::new(false), unattended: Mutex::new(false) }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().map(|settings| *settings).unwrap_or_default()
    }

    pub fn state_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    pub fn unattended(&self, unattended: bool) {
        if let Ok(mut known) = self.unattended.lock() {
            *known = unattended;
        }
    }

    /// Whether a downloaded version goes in without asking (see `Settings::installs_alone`).
    pub fn installs_alone(&self) -> bool {
        let unattended = self.unattended.lock().map(|known| *known).unwrap_or(false);
        self.settings().installs_alone(unattended)
    }

    /// The core said whether this computer is added: the start-up entry follows.
    pub fn enrolled(&self, enrolled: bool) {
        if let Ok(mut known) = self.enrolled.lock() {
            *known = enrolled;
        }
        autostart::apply(enrolled, self.settings().start_with_computer);
    }
}

#[derive(Serialize)]
pub struct Info {
    name: &'static str,
    version: String,
    automatic_updates: bool,
    start_with_computer: bool,
    /// Whether a downloaded version is installed without asking, as it stands now.
    install_updates_alone: bool,
    /// False for a copy that cannot register itself: the switch is then not shown.
    can_start_with_computer: bool,
}

#[tauri::command]
pub fn app_info(app: AppHandle, shell: tauri::State<'_, Shell>) -> Info {
    let settings = shell.settings();
    Info {
        name: paths::app_name(paths::DEV),
        version: app.package_info().version.to_string(),
        automatic_updates: settings.automatic_updates,
        start_with_computer: settings.start_with_computer,
        install_updates_alone: shell.installs_alone(),
        can_start_with_computer: autostart::supported(),
    }
}

/// Turns one of the app's switches on or off and remembers it.
#[tauri::command]
pub fn app_set(app: AppHandle, shell: tauri::State<'_, Shell>, name: String, on: bool) -> Result<(), String> {
    let changed = {
        let mut settings = shell.settings.lock().map_err(|_| "the settings are not available".to_owned())?;
        match name.as_str() {
            "automatic_updates" => settings.automatic_updates = on,
            "start_with_computer" => settings.start_with_computer = on,
            "install_updates_alone" => settings.install_updates_alone = Some(on),
            _ => return Err(format!("no such switch: {name}")),
        }
        *settings
    };
    settings::save(&shell.state_dir, changed).map_err(|error| format!("the setting could not be saved: {error}"))?;
    if name == "start_with_computer" {
        let enrolled = shell.enrolled.lock().map(|known| *known).unwrap_or(false);
        autostart::apply(enrolled, on);
    }
    if on && name != "start_with_computer" {
        // A version may already be waiting for exactly this yes.
        std::thread::spawn(move || crate::updater::install_if_alone(&app));
    }
    Ok(())
}

/// Opens one of the app's known pages in the person's browser.
#[tauri::command]
pub fn open_link(app: AppHandle, name: String) -> Result<(), String> {
    let address = links::address(&name).ok_or_else(|| format!("no such page: {name}"))?;
    app.opener().open_url(address, None::<&str>).map_err(|error| error.to_string())
}

/// Shows the log file in the system's file manager.
#[tauri::command]
pub fn show_log(app: AppHandle, shell: tauri::State<'_, Shell>) -> Result<(), String> {
    app.opener().reveal_item_in_dir(shell.state_dir.join("logs").join("remvanta.log")).map_err(|error| error.to_string())
}

/// Stops the app for good: this computer can no longer be reached until it is started again.
#[tauri::command]
pub fn app_quit(app: AppHandle) {
    app.exit(0);
}
