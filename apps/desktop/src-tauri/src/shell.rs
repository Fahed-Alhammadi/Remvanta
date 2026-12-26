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
    known: Mutex<Known>,
}

/// How others reach this computer, as the core last said.
#[derive(Debug, Clone, Copy, Default)]
struct Known {
    /// It is added to a server.
    enrolled: bool,
    /// People of its group may use it when nobody is at it.
    unattended: bool,
    no_files: bool,
    /// Its direct connections are turned on, whether or not they work right now. None until
    /// the core has said so.
    direct: Option<bool>,
}

impl Known {
    /// Whether others reach this computer at all: then the app starts with it.
    fn reached(self) -> Option<bool> {
        if self.enrolled { Some(true) } else { self.direct }
    }

    /// Whether it is used with nobody at it to press a button.
    fn far(self) -> bool {
        self.unattended || self.direct == Some(true)
    }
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
        Shell { state_dir, settings: Mutex::new(settings), known: Mutex::default() }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().map(|settings| *settings).unwrap_or_default()
    }

    pub fn state_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    /// Whether whoever connects can use this person's files, as the core last said.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn has_files(&self) -> bool {
        !self.known().no_files
    }

    /// Whether people connect to this computer with nobody here, as the core last said.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is_unattended(&self) -> bool {
        self.known().unattended
    }

    fn known(&self) -> Known {
        self.known.lock().map(|known| *known).unwrap_or_default()
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub fn is_direct(&self) -> bool {
        self.known().direct == Some(true)
    }

    /// Whether a downloaded version goes in without asking (see `Settings::installs_alone`).
    pub fn installs_alone(&self) -> bool {
        self.settings().installs_alone(self.known().far())
    }

    /// The core said whether this computer is added, and used with nobody here: the start-up
    /// entry follows.
    pub fn on_server(&self, enrolled: bool, unattended: bool, files: bool) {
        self.learn(|known| (known.enrolled, known.unattended, known.no_files) = (enrolled, unattended, !files));
    }

    /// The core said whether this computer is reached directly.
    pub fn directly(&self, direct: bool) {
        self.learn(|known| known.direct = Some(direct));
    }

    fn learn(&self, how: impl FnOnce(&mut Known)) {
        if let Ok(mut known) = self.known.lock() {
            how(&mut known);
        }
        self.start_up();
    }

    fn start_up(&self) {
        if let Some(reached) = self.known().reached() {
            autostart::apply(reached, self.settings().start_with_computer);
        }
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

/// Asks an administrator (the system's own question) to turn one of the service's switches on or off:
/// "connect when nobody is here" (`unattended`) or `files`.
#[tauri::command]
pub fn service_switch(what: String, on: bool) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        // One of these words and nothing a page made up: an administrator runs it.
        crate::service::system::elevate(match (what.as_str(), on) {
            ("unattended", true) => "service-unattended on",
            ("unattended", false) => "service-unattended off",
            ("files", true) => "service-files on",
            ("files", false) => "service-files off",
            _ => return Err("There is no such switch.".into()),
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (what, on);
        Err("This computer has no Remvanta service.".into())
    }
}

/// One change of the service's direct connections (one of the core's commands), made by an
/// administrator. Gives what the service says afterwards.
#[tauri::command(async)]
pub fn service_direct(command: serde_json::Value) -> Result<serde_json::Value, String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        crate::service::system::converse(true, "service-direct", |talk| match command["commands"].as_array() {
            // Several changes with one question: the first that fails ends it.
            Some(commands) => commands.iter().try_fold(serde_json::Value::Null, |_, command| talk.ask(command)),
            None => talk.ask(&command),
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = command;
        Err("This computer has no Remvanta service.".into())
    }
}

/// Sets the service up on a PC that is on no server, and hands it the direct connections.
/// `move_only`: the service is there already and only takes them over.
#[tauri::command(async)]
pub fn service_set_up(app: AppHandle, move_only: bool) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        crate::pipe::set_up(&app, move_only, if move_only { "service-direct" } else { "service-setup" })?.map_or(Ok(()), Err)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (app, move_only);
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
        shell.start_up();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn known(enrolled: bool, unattended: bool, direct: Option<bool>) -> Known {
        Known { enrolled, unattended, no_files: false, direct }
    }

    #[test]
    fn the_app_starts_with_the_computer_once_others_reach_it_either_way() {
        assert_eq!(known(true, false, Some(false)).reached(), Some(true));
        assert_eq!(known(false, false, Some(true)).reached(), Some(true));
        assert_eq!(known(false, false, Some(false)).reached(), Some(false));
        // Until the core has said both, nothing is changed: an entry is not taken away and
        // put back at every start.
        assert_eq!(known(false, false, None).reached(), None);
    }

    #[test]
    fn a_computer_used_with_nobody_there_is_one_either_way() {
        assert!(known(true, true, None).far());
        assert!(known(false, false, Some(true)).far());
        assert!(!known(true, false, Some(false)).far());
    }
}
