//! What the pages ask of the app itself (not of the core): its version and switches, a
//! page of the outside world, the log file.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};

use remvanta_engine::Command;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::pipe::{self, Held, Pipe};
use crate::settings::{self, Settings};
use crate::standing::Standing;
use crate::{autostart, links, paths, service, standing, trial};

pub struct Shell {
    state_dir: PathBuf,
    settings: Mutex<Settings>,
    /// How this computer stands, as it was worked out last (`standing.rs`).
    standing: Mutex<Standing>,
    /// Wakes the thread that works it out. The other end is taken by that thread.
    nudge: Sender<()>,
    news: Mutex<Option<Receiver<()>>>,
    /// What an administrator is being asked for (`Standing::busy`), or empty.
    busy: Mutex<&'static str>,
}

/// The service is being set up.
const SETUP: &str = "setup";
/// An administrator is being asked for something else.
const ASKED: &str = "asked";

/// Said to who comes second.
const ONE_AT_A_TIME: &str = "An administrator is being asked already.";

/// One thing at a time that needs an administrator, and none while a new version is tried: the core that
/// runs is needed until all is said.
fn begin(busy: &Mutex<&'static str>, what: &'static str, hold: impl FnOnce() -> Option<Held>) -> Result<Held, String> {
    let mut busy = busy.lock().map_err(|_| pipe::NO_CORE)?;
    if !busy.is_empty() {
        return Err(ONE_AT_A_TIME.into());
    }
    let held = hold().ok_or(pipe::NO_CORE)?;
    *busy = what;
    Ok(held)
}

/// Runs what needs an administrator, on a thread of its own.
async fn with_administrator(
    app: AppHandle,
    what: &'static str,
    work: impl FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    apart(move || {
        let turn = Turn::take(&app, what)?;
        let done = work(&app);
        drop(turn);
        done
    })
    .await?
}

struct Turn {
    app: AppHandle,
    held: Option<Held>,
}

impl Turn {
    fn take(app: &AppHandle, what: &'static str) -> Result<Turn, String> {
        let shell = app.state::<Shell>();
        let held = begin(&shell.busy, what, || app.state::<Pipe>().hold())?;
        shell.nudge();
        Ok(Turn { app: app.clone(), held: Some(held) })
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.held = None;
        let shell = self.app.state::<Shell>();
        *shell.busy.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = "";
        shell.nudge();
        // A version that waited for this may go in now.
        let app = self.app.clone();
        std::thread::spawn(move || crate::updater::install_if_alone(&app));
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
        let (nudge, news) = channel();
        Shell {
            state_dir,
            settings: Mutex::new(settings),
            standing: Mutex::default(),
            nudge,
            news: Mutex::new(Some(news)),
            busy: Mutex::new(""),
        }
    }

    /// What an administrator is being asked for right now, or empty.
    pub fn busy(&self) -> &'static str {
        self.busy.lock().map(|busy| *busy).unwrap_or_default()
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().map(|settings| *settings).unwrap_or_default()
    }

    pub fn state_dir(&self) -> &std::path::Path {
        &self.state_dir
    }

    pub fn standing(&self) -> Standing {
        self.standing.lock().map(|standing| standing.clone()).unwrap_or_default()
    }

    /// Takes the new standing and gives the one before it.
    pub fn stands(&self, now: Standing) -> Standing {
        self.standing.lock().map(|mut standing| std::mem::replace(&mut *standing, now)).unwrap_or_default()
    }

    /// Something changed: how this computer stands is looked at now, not in a few seconds.
    pub fn nudge(&self) {
        let _ = self.nudge.send(());
    }

    /// For the one thread that looks.
    pub fn news(&self) -> Option<Receiver<()>> {
        self.news.lock().ok()?.take()
    }

    /// Whether a downloaded version goes in without asking (see `Settings::installs_alone`).
    pub fn installs_alone(&self, offered: &str) -> bool {
        installs_alone(&self.settings(), &self.standing(), offered)
    }

    /// The entry that starts the app with the computer follows how the computer stands.
    pub fn start_up(&self) {
        if let Some(reached) = self.standing().reached {
            autostart::apply(reached, self.settings().start_with_computer);
        }
    }
}

/// A person's choice counts. Without one the app installs a version alone where it is used with
/// nobody there. Where the service shares the computer it follows the service: that one has tried
/// the version on this computer already, and the app is not what makes it reachable.
fn installs_alone(settings: &Settings, now: &Standing, offered: &str) -> bool {
    let follows = now.by_service && trial::at_least(&now.service_version, offered);
    settings.installs_alone(now.far || follows)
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
    let (settings, now) = (shell.settings(), shell.standing());
    Info {
        name: paths::app_name(paths::DEV),
        version: app.package_info().version.to_string(),
        automatic_updates: settings.automatic_updates,
        start_with_computer: settings.start_with_computer,
        install_updates_alone: settings.installs_alone(now.far || now.by_service),
        can_start_with_computer: autostart::supported(),
    }
}

/// How this computer stands. The event `standing` says when it changes.
#[tauri::command]
pub fn standing(shell: tauri::State<'_, Shell>) -> Standing {
    shell.standing()
}

/// Work that waits for a server or an administrator, away from the threads that everything else needs.
async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|error| error.to_string())
}

/// Who asks the server to add this computer.
#[derive(Debug, PartialEq, Eq)]
enum Asks {
    App,
    Service,
}

/// `wanted`: the person ticked "also after a restart". Over plain http the person here must
/// compare the code, which the service has nobody to ask for: there the app asks, as long as it is
/// the one that shares this computer.
fn who_asks(https: bool, wanted: bool, now: &Standing) -> Result<Asks, &'static str> {
    match (https, now.by_service) {
        (true, true) => Ok(Asks::Service),
        (false, true) => Err(service::NO_HTTPS),
        (true, false) if wanted && now.can_have_service => Ok(Asks::Service),
        _ => Ok(Asks::App),
    }
}

/// Asks a server to add this computer. The server is looked at first, so that nobody is asked for
/// an administrator for a mistyped address. `service`: with the service, which is set up for it.
/// Comes back once the request is on its way; the standing shows the code.
#[tauri::command]
pub async fn add_here(app: AppHandle, server: String, unattended: bool, service: bool) -> Result<(), String> {
    apart(move || add(&app, &server, unattended, service)).await?
}

fn add(app: &AppHandle, server: &str, unattended: bool, wanted: bool) -> Result<(), String> {
    let found = remvanta_engine::look_at_server(server).map_err(|failed| match failed.code.as_str() {
        // What a proxy says when the server behind it is not there.
        "ERROR" => "The server answered with an error. Check the address, or try again in a few minutes.".to_owned(),
        _ => failed.message,
    })?;
    let (shell, pipe) = (app.state::<Shell>(), app.state::<Pipe>());
    if who_asks(found.https, wanted, &shell.standing())? == Asks::App {
        if !shell.busy().is_empty() {
            return Err(ONE_AT_A_TIME.into());
        }
        // The core does not know yet that its enrollment is one nobody can connect to: an older server does
        // not say it, and one that is away cannot. It would call this computer added already.
        let said = pipe.said().unwrap_or_default();
        if said.enrolled && said.app_only != Some(true) && said.refused.is_empty() && standing::was_handed_over(shell.state_dir()) {
            pipe.send(Command::Unenroll);
        }
        let ask = Command::AskToJoin { server: found.address, name: String::new(), unattended, request: String::new() };
        return if pipe.send(ask) { Ok(()) } else { Err(pipe::NO_CORE.into()) };
    }
    // The service's own program where it runs and knows how to ask. Else this one, which puts
    // the service in place or starts it.
    let there = service::seen()
        .is_some_and(|seen| seen.runs && seen.status.is_some_and(|status| service::knows_asking(&status.version, service::VERSION)));
    // A switch for files the person never touched is on.
    let files = pipe.said().is_none_or(|said| said.files);
    let words = if there { service::ask_again_arguments } else { service::ask_arguments }(&found.address, unattended, files);
    let words = words.ok_or("The service cannot be given this address. Type only the address of your server.")?;
    let _turn = Turn::take(app, if there { ASKED } else { SETUP })?;
    if let Some(message) = pipe::set_up(app, there, &words)? {
        remvanta_engine::note(&message);
    }
    Ok(())
}

/// Whether the service can take this computer over from the app now.
fn may_take_over(now: &Standing) -> Result<(), &'static str> {
    match now {
        Standing { by_service: true, .. } => Err("This computer belongs to the service already."),
        Standing { can_have_service: false, .. } => Err("The service cannot be set up on this computer."),
        Standing { online: false, .. } => Err("This computer is not connected to its server right now. Try again in a moment."),
        _ => Ok(()),
    }
}

/// Hands this computer from the app to the service, which is put in place for it. Comes back when the service
/// shares it.
#[tauri::command]
pub async fn set_up_service(app: AppHandle) -> Result<(), String> {
    with_administrator(app, SETUP, |app| {
        may_take_over(&app.state::<Shell>().standing())?;
        pipe::take_over(app)
    })
    .await
}

/// Starts a service again that does not run, with its program put in place anew where this app has
/// a version that is as new. One that is gone is set up again, and finds the identity it left on this computer.
#[tauri::command]
pub async fn service_repair(app: AppHandle) -> Result<(), String> {
    with_administrator(app, SETUP, |_| service::administer(false, "service-setup")).await
}

/// Lets the service forget its server. Its entry there stays until somebody removes it on the web page.
#[tauri::command]
pub async fn service_leave(app: AppHandle) -> Result<(), String> {
    with_administrator(app, ASKED, |_| {
        service::can_leave(service::seen().as_ref(), service::VERSION)?;
        service::administer(true, "service-leave")
    })
    .await
}

/// Asks an administrator (the system's own question) to turn one of the service's switches on or off:
/// "connect when nobody is here" (`unattended`) or `files`. Comes back when it is done.
#[tauri::command]
pub async fn service_switch(app: AppHandle, what: String, on: bool) -> Result<(), String> {
    // One of these words and nothing a page made up: an administrator runs it.
    let words = match (what.as_str(), on) {
        ("unattended", true) => "service-unattended on",
        ("unattended", false) => "service-unattended off",
        ("files", true) => "service-files on",
        ("files", false) => "service-files off",
        _ => return Err("There is no such switch.".into()),
    };
    with_administrator(app, ASKED, move |_| {
        let status = service::seen().and_then(|seen| seen.status).unwrap_or_default();
        // The service's own program carries it out. An older one takes a word it does not know
        // for a start of the app, and would open that as an administrator.
        if what == "files" && status.files.is_none() {
            return Err("The service on this PC does not have this switch yet. It updates itself.".to_owned());
        }
        // Before 0.8 it did not say what came of a switch.
        if trial::at_least("0.7.99", &status.version) { service::administer_unheard(words) } else { service::administer(true, words) }
    })
    .await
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
        shell.nudge();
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

    #[test]
    fn the_app_follows_the_service_when_the_person_has_not_chosen() {
        let shared = |version: &str| Standing { by_service: true, service_version: version.into(), ..Standing::default() };
        let nobody_chose = Settings::default();
        assert!(installs_alone(&nobody_chose, &shared("0.12.0"), "0.12.0"));
        assert!(installs_alone(&nobody_chose, &shared("0.12.1"), "0.12.0"));
        assert!(!installs_alone(&nobody_chose, &shared("0.11.0"), "0.12.0"), "the service has not tried it here yet");
        assert!(!installs_alone(&nobody_chose, &shared(""), "0.12.0"), "it has not said which it is");
        let no = Settings { install_updates_alone: Some(false), ..nobody_chose };
        assert!(!installs_alone(&no, &shared("0.12.0"), "0.12.0"));
        // A service that is only set up is not what makes the computer reachable.
        let own = Standing { by_service: false, ..shared("0.12.0") };
        assert!(!installs_alone(&nobody_chose, &own, "0.12.0"));
        assert!(installs_alone(&nobody_chose, &Standing { far: true, ..own }, "0.12.0"));
    }

    #[test]
    fn an_administrator_is_asked_for_one_thing_at_a_time() {
        let (busy, pipe) = (Mutex::new(""), Pipe::default());
        let held = begin(&busy, SETUP, || pipe.hold()).unwrap();
        assert_eq!(*busy.lock().unwrap(), "setup");
        assert_eq!(begin(&busy, ASKED, || pipe.hold()).err().as_deref(), Some("An administrator is being asked already."));
        assert_eq!(*busy.lock().unwrap(), "setup", "the second one changes nothing");
        drop(held);
        *busy.lock().unwrap() = "";
        // A new version is being tried.
        let held = pipe.hold();
        assert_eq!(begin(&busy, ASKED, || pipe.hold()).err().as_deref(), Some(pipe::NO_CORE));
        assert_eq!(*busy.lock().unwrap(), "", "and nobody is asked");
        drop(held);
        assert!(begin(&busy, ASKED, || pipe.hold()).is_ok());
        // Its core is stopped, and the app ends or starts again: nobody would hear what came of it.
        *busy.lock().unwrap() = "";
        pipe.shutdown();
        assert_eq!(begin(&busy, SETUP, || pipe.hold()).err().as_deref(), Some(pipe::NO_CORE));
        assert_eq!(*busy.lock().unwrap(), "");
    }

    #[test]
    fn the_service_takes_over_only_what_the_app_shares_and_the_server_knows() {
        let good = Standing { can_have_service: true, online: true, ..Standing::default() };
        assert!(may_take_over(&good).is_ok());
        assert!(may_take_over(&Standing { by_service: true, ..good.clone() }).is_err());
        assert!(may_take_over(&Standing { can_have_service: false, ..good.clone() }).is_err());
        assert!(may_take_over(&Standing { online: false, ..good }).is_err());
    }

    #[test]
    fn the_service_asks_only_where_it_can() {
        let new = Standing { can_have_service: true, ..Standing::default() };
        assert_eq!(who_asks(true, true, &new), Ok(Asks::Service));
        assert_eq!(who_asks(true, false, &new), Ok(Asks::App), "the person does not want it");
        assert_eq!(who_asks(false, true, &new), Ok(Asks::App), "somebody must compare the code");
        assert_eq!(who_asks(true, true, &Standing::default()), Ok(Asks::App), "a Mac, for one");
        // Where the service shares the computer the app has nothing to ask for.
        let shared = Standing { by_service: true, ..Standing::default() };
        assert_eq!(who_asks(true, false, &shared), Ok(Asks::Service));
        assert_eq!(who_asks(false, true, &shared), Err(service::NO_HTTPS));
    }
}
