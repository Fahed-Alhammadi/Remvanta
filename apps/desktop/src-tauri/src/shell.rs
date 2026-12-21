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
        #[allow(unused_mut)]
        let mut settings = settings::load(&state_dir);
        // The Mac app before 0.4.0 kept this switch in the app's defaults: a person who
        // turned it off there is not signed up again by the move.
        #[cfg(target_os = "macos")]
        if !state_dir.join("app.json").exists()
            && let Some(chosen) = crate::mac::old_start_choice()
        {
            settings.start_with_computer = chosen;
        }
        Shell { state_dir, settings: Mutex::new(settings), enrolled: Mutex::new(false), unattended: Mutex::new(false) }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().map(|settings| *settings).unwrap_or_default()
    }

    pub fn state_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    /// Whether people connect to this computer with nobody here, as the core last said.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is_unattended(&self) -> bool {
        self.unattended.lock().map(|known| *known).unwrap_or(false)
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
    /// The system service is set up on this PC and makes it reachable, so the app
    /// itself does not.
    service: bool,
    /// This system can have the service at all (Windows, Linux).
    service_possible: bool,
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
        service: crate::service::installed(),
        service_possible: cfg!(any(windows, target_os = "linux")),
    }
}

/// What the service on this PC says about itself. None where there is no service, or when
/// it has said nothing yet.
#[tauri::command]
pub fn service_status() -> Option<crate::service::Status> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        crate::service::system::read_status()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// Asks an administrator (the system's own question) to turn the service's "connect when
/// nobody is here" on or off.
#[tauri::command]
pub fn service_switch(on: bool) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        crate::service::system::elevate(if on { "service-unattended on" } else { "service-unattended off" })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = on;
        Err("This computer has no Remvanta service.".into())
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

#[derive(Serialize)]
pub struct Allowed {
    system: &'static str,
    screen: &'static str,
    control: &'static str,
}

/// What the system lets the app do: share the screen, use the mouse and keyboard.
#[tauri::command]
pub fn permissions() -> Allowed {
    let now = remvanta_engine::permissions::current();
    Allowed { system: paths::system(), screen: now.screen, control: now.control }
}

/// The person pressed Allow: the system's own question is shown. macOS shows its question
/// for screen recording once per app and stays silent afterwards, so a second press opens
/// the system's settings at the right place. Its question for Accessibility always comes
/// and leads there itself.
#[tauri::command]
pub fn permission_ask(app: AppHandle, name: String) -> Result<(), String> {
    static ASKED_SCREEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    match name.as_str() {
        "screen" => {
            let granted = remvanta_engine::permissions::request_screen();
            let again = ASKED_SCREEN.swap(true, std::sync::atomic::Ordering::Relaxed);
            if !granted && again && cfg!(target_os = "macos") {
                let address = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
                app.opener().open_url(address, None::<&str>).map_err(|error| error.to_string())?;
            }
        }
        "control" => {
            remvanta_engine::permissions::request_control();
        }
        _ => return Err(format!("no such permission: {name}")),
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
