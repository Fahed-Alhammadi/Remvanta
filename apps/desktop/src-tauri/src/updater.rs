//! Updates, with Tauri's updater: it reads the feed, downloads the new build, checks its
//! signature against this project's key and puts it in place. This file decides when that
//! happens and tells the pages. The app restarts for it when the person asks, or by itself
//! when they allowed that (`installs_alone`) and nobody is connected (ADR 0015). Either way
//! the new version is tried on this computer first (`trial.rs`, ADR 0019).
//!
//! What the pages are told is the `update` event of docs/core-interface.md, with the same
//! states the earlier apps used: `idle`, `checking`, `current`, `downloading`, `ready`
//! (downloaded and checked: offer "Restart to update"), `trying` (it is being tried, and
//! this computer cannot be reached meanwhile), `manual` (a newer version exists and this copy
//! cannot replace itself), `failed`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::pipe::{Held, Pipe};
use crate::shell::Shell;
use crate::tray::Tray;
use crate::{hooks, paths, trial};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub state: &'static str,
    pub version: String,
    pub notes: String,
    pub error: String,
    /// This version was tried on this computer and did not get in.
    pub refused: bool,
}

/// The report as the event the pages take.
pub fn event(report: &Report) -> String {
    serde_json::json!({"event": "update", "state": report.state, "version": report.version, "notes": report.notes, "error": report.error,
        "refused": report.refused})
    .to_string()
}

/// Whether this copy of the app can put a new version in its own place: an AppImage on
/// Linux, an installed copy on Windows (the installer leaves `uninstall.exe` next to the
/// program), an app bundle on a Mac. A development build never does.
pub fn replaceable(system: &str, dev: bool, appimage: bool, uninstaller: bool, bundle: bool) -> bool {
    !dev && match system {
        "linux" => appimage,
        "windows" => uninstaller,
        "macos" => bundle,
        _ => false,
    }
}

/// Whether the app looks for a new version by itself: only with the person's switch on,
/// and never in a development build, unless a test gave it a feed of its own.
pub fn looks_alone(switch: bool, dev: bool, test_feed: bool) -> bool {
    switch && (!dev || test_feed)
}

/// What decides whether a waiting version goes in without asking.
pub struct Alone {
    /// The switch "Update automatically".
    pub automatic: bool,
    /// The switch "Install updates without asking", or what stands in for it.
    pub wanted: bool,
    /// Someone is asking for this computer or connected, either way round, or an administrator is
    /// being asked for the service.
    pub busy: bool,
    /// It has not failed here before, or it is time to try it again (`trial::may_try`).
    pub may_try: bool,
}

/// Whether the waiting version is installed now, with nobody asked. Never while someone is
/// connected.
pub fn installs_alone(alone: &Alone) -> bool {
    alone.automatic && alone.wanted && !alone.busy && alone.may_try
}

/// The note the app leaves before it starts again after an update or a trial, in its state
/// folder: whether the copy that starts next shows its window. A copy started with the
/// computer still has `--background` among its words, and nobody asked for this start.
const NOTE: &str = "update-alone";
const SHOW: &str = "show";
/// A note older than this is from an install that never started the app again.
const NOTE_LIFE: Duration = Duration::from_secs(10 * 60);

pub fn leave_note(state_dir: &Path, show: bool) -> std::io::Result<()> {
    std::fs::write(state_dir.join(NOTE), if show { SHOW } else { "quiet" })
}

/// Whether to show a window, when this start is one the app did by itself a moment ago. The
/// note is taken away, whatever its age, so it counts once.
pub fn started_again(state_dir: &Path, now: SystemTime) -> Option<bool> {
    let note = state_dir.join(NOTE);
    let written = std::fs::metadata(&note).and_then(|data| data.modified()).ok()?;
    // The versions before 0.8 wrote their number here, and meant: no window.
    let show = std::fs::read_to_string(&note).is_ok_and(|text| text.trim() == SHOW);
    let _ = std::fs::remove_file(&note);
    now.duration_since(written).is_ok_and(|age| age < NOTE_LIFE).then_some(show)
}

/// Whether this running copy can replace itself. (A test run says so itself.)
fn can_replace() -> bool {
    let program = std::env::current_exe().unwrap_or_default();
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from).is_some_and(|file| file.is_file());
    let uninstaller = program.parent().is_some_and(|folder| folder.join("uninstall.exe").is_file());
    #[cfg(target_os = "macos")]
    let bundle = crate::mac::own_bundle_replaceable(&program);
    #[cfg(not(target_os = "macos"))]
    let bundle = false;
    if hooks::dev_option("UPDATE_FEED").is_some() {
        return appimage || (cfg!(windows) && uninstaller) || (cfg!(target_os = "macos") && bundle);
    }
    replaceable(paths::system(), paths::DEV, appimage, uninstaller, bundle)
}

struct Slot {
    busy: bool,
    /// A newer version, downloaded and checked, waiting for the person's restart.
    ready: Option<(Update, Vec<u8>)>,
    last: Report,
}

/// Where updating stands.
pub struct Updater(Mutex<Slot>);

impl Default for Updater {
    fn default() -> Self {
        Updater(Mutex::new(Slot { busy: false, ready: None, last: Report { state: "idle", ..Report::default() } }))
    }
}

impl Updater {
    /// What was said last, for a window that opens later.
    pub fn last(&self) -> String {
        self.0.lock().map(|slot| event(&slot.last)).unwrap_or_default()
    }
}

fn say(app: &AppHandle, report: Report) {
    let json = event(&report);
    if let Ok(mut slot) = app.state::<Updater>().0.lock() {
        slot.last = report;
    }
    let _ = app.emit("core", json);
}

/// Looks for a newer version and, when this copy can replace itself, downloads it and
/// checks its signature. Does nothing while an earlier look is still running.
pub async fn check(app: AppHandle) {
    {
        let updater = app.state::<Updater>();
        let Ok(mut slot) = updater.0.lock() else { return };
        if slot.busy {
            return;
        }
        // One that did not work here makes room: a newer one may be out, with the repair.
        let tries = trial::remembered(app.state::<Shell>().state_dir());
        slot.ready.take_if(|(update, _)| trial::failed_before(tries.as_ref(), &update.version));
        if slot.ready.is_some() {
            let again = event(&slot.last);
            drop(slot);
            let _ = app.emit("core", again);
            // It may have waited for somebody to leave.
            std::thread::spawn(move || install_if_alone(&app));
            return;
        }
        slot.busy = true;
    }
    say(&app, Report { state: "checking", ..Report::default() });
    let report = look(&app).await.unwrap_or_else(|error| Report { state: "failed", error, ..Report::default() });
    if let Ok(mut slot) = app.state::<Updater>().0.lock() {
        slot.busy = false;
    }
    say(&app, report);
    // On a thread of its own: it may wait for a session to end.
    std::thread::spawn(move || install_if_alone(&app));
}

/// Installs the version that waits, with nobody asked, when the rules allow it right now.
/// Called when a version becomes ready, when the last session ends, when an administrator has
/// answered, when the person turns the switch on and when the service on this computer became another version.
pub fn install_if_alone(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let Some(offered) = app.state::<Updater>().0.lock().ok().and_then(|slot| slot.ready.as_ref().map(|(update, _)| update.version.clone()))
    else {
        return;
    };
    let alone = Alone {
        automatic: shell.settings().automatic_updates,
        wanted: shell.installs_alone(&offered),
        busy: app.state::<Pipe>().busy() || app.state::<Pipe>().is_held(),
        may_try: trial::may_try(trial::remembered(shell.state_dir()).as_ref(), &offered, trial::now()),
    };
    if installs_alone(&alone) {
        install(app, true);
    }
}

/// What came of trying a version.
enum Tried {
    Works,
    /// It does not work here, or that could not be told. The core was stopped for it.
    Not,
    /// Someone connected meanwhile, or the service is being set up. Nothing was stopped.
    Busy,
    /// This computer could not try it, a full disk for one. Nothing was stopped.
    Unable(String),
}

/// Tries the downloaded version on this computer, puts it in place when it works, and starts
/// the app again: as the new version, or as this one. (On Windows the installer ends this
/// program itself.) Takes up to a few minutes: never on the app's main thread.
fn install(app: &AppHandle, alone: bool) {
    let ready = app.state::<Updater>().0.lock().ok().and_then(|mut slot| {
        slot.busy |= slot.ready.is_some();
        slot.ready.take()
    });
    let Some((update, bytes)) = ready else { return };
    let version = update.version.clone();
    let before = app.state::<Updater>().0.lock().map(|slot| slot.last.clone()).unwrap_or_default();
    let works = match try_out(app, &version, &bytes, alone) {
        Tried::Works => true,
        Tried::Not => false,
        Tried::Busy => {
            if let Ok(mut slot) = app.state::<Updater>().0.lock() {
                slot.busy = false;
                slot.ready = Some((update, bytes));
            }
            say(app, before);
            // They may have left again already.
            return install_if_alone(app);
        }
        Tried::Unable(error) => {
            remvanta_engine::note(&format!("update: version {version} could not be tried: {error}"));
            if let Ok(mut slot) = app.state::<Updater>().0.lock() {
                slot.busy = false;
            }
            return say(app, Report { state: "failed", version, error, ..Report::default() });
        }
    };
    let state_dir = app.state::<Shell>().state_dir().to_owned();
    let show = app
        .webview_windows()
        .iter()
        // The panel is no window somebody works in: with only that one open the new version starts quietly.
        .any(|(label, window)| label != crate::panel::LABEL && window.is_visible().unwrap_or(false));
    if let Err(error) = leave_note(&state_dir, show) {
        remvanta_engine::note(&format!("update: no note could be left for the next start: {error}"));
    }
    let mut replaced = false;
    if works {
        remvanta_engine::note(&format!("update: installing version {version}, then starting again"));
        match update.install(bytes) {
            Ok(()) => {
                on_the_disk();
                replaced = true;
            }
            Err(error) => remvanta_engine::note(&format!("update: version {version} could not be installed: {error}")),
        }
    }
    // The core was stopped for the trial, so this version starts again too when it stays.
    start_again(app, replaced, show)
}

fn start_again(app: &AppHandle, replaced: bool, show: bool) {
    // On a system without FUSE the package unpacks itself to run and waits for the app. Some
    // remove that folder afterwards, and the same package would unpack itself into the same
    // one: it is started once the one around this app has ended.
    #[cfg(target_os = "linux")]
    if !replaced
        && let Ok(package) = std::env::var("APPIMAGE")
        && let around = format!("/proc/{}/exe", std::os::unix::process::parent_id())
        && std::fs::read_link(&around).is_ok_and(|program| program == Path::new(&package))
    {
        let wait =
            r#"around=$1; shift; n=0; while readlink "$around" >/dev/null && [ "$n" -lt 60 ]; do sleep 0.5; n=$((n + 1)); done; exec "$@""#;
        let started = Command::new("/bin/sh").args(["-c", wait, "sh", &around, &package]).args(std::env::args_os().skip(1)).spawn();
        if started.is_ok() {
            return app.exit(0);
        }
    }
    // Tauri's restart opens a second copy beside this one, and the Dock shows two.
    #[cfg(target_os = "macos")]
    if crate::relaunch::once_ended(!show) {
        return app.exit(0);
    }
    let _ = (replaced, show);
    app.restart()
}

/// Holds the core for a trial, and says so (`tell`) only then: while an administrator is being asked nothing is
/// tried, and this computer can be reached. The person's press waits for that. None: with nobody asked it does
/// not, for the end of that calls again.
fn hold_for_trial(pipe: &Pipe, alone: bool, tell: impl FnOnce()) -> Option<Held> {
    loop {
        match pipe.hold() {
            Some(held) => {
                tell();
                return Some(held);
            }
            None if alone => return None,
            None => std::thread::sleep(Duration::from_millis(500)),
        }
    }
}

/// Whether the downloaded version works on this computer. This app's core is stopped for it:
/// there is one computer with this identity, and one port. Everything that can fail for a
/// reason of this computer's own comes before that.
fn try_out(app: &AppHandle, version: &str, bytes: &[u8], alone: bool) -> Tried {
    let state_dir = app.state::<Shell>().state_dir().to_owned();
    let trial = trial::folder(&state_dir);
    let pipe = app.state::<Pipe>();
    let unable = |error: String| {
        // First the folder: it may be what fills the disk.
        trial::remove_folder(&trial);
        trial::postpone(&state_dir, version, false);
        Tried::Unable(error)
    };
    // What works here is looked at below and must not change until the trial is over.
    let trying = || say(app, Report { state: "trying", version: version.to_owned(), ..Report::default() });
    let Some(_held) = hold_for_trial(&pipe, alone, trying) else { return Tried::Busy };
    let mut program = match trial::make_folder(&trial).map_err(|error| error.to_string()).and_then(|()| unpack(bytes, &trial)) {
        Ok(program) => program,
        Err(error) => return unable(error),
    };
    let since = std::time::Instant::now();
    while !(alone && pipe.busy()) && !trial::settled(pipe.added(), pipe.needs().online, since.elapsed()) {
        std::thread::sleep(Duration::from_millis(500));
    }
    if alone && pipe.busy() {
        trial::remove_folder(&trial);
        return Tried::Busy;
    }
    if let Err(error) = trial::prepare(&trial, &state_dir, &state_dir, version) {
        return unable(error);
    }
    let needs = pipe.needs();
    // From here on the app ends or starts again, whatever comes of the trial, and nobody else gets the core.
    pipe.shutdown();
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray) = handle.try_state::<Tray>() {
            tray.say("Checking a new version");
        }
    });
    program.arg(trial::WORD).arg(&trial);
    let verdict = trial::run(&mut program, &trial, &state_dir, version, needs, &|| false);
    trial::remove_folder(&trial);
    if verdict == trial::Verdict::Works { Tried::Works } else { Tried::Not }
}

/// Takes the program out of the downloaded file, whose signature was checked, into the
/// trial's folder. Nothing of the installed app is touched.
#[cfg(target_os = "linux")]
fn unpack(bytes: &[u8], trial: &Path) -> Result<Command, String> {
    use std::os::unix::fs::PermissionsExt;
    let file = trial.join("Remvanta.AppImage");
    std::fs::write(&file, bytes)
        .and_then(|()| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o700)))
        .map_err(|error| error.to_string())?;
    let mut program = Command::new(file);
    let own = std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)));
    program.env_clear().envs(trial::environment(own, std::env::var("APPDIR").ok().as_deref()));
    Ok(program)
}

#[cfg(windows)]
fn unpack(bytes: &[u8], trial: &Path) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    let (setup, out) = (trial.join("Setup.exe"), trial.join("program"));
    std::fs::write(&setup, bytes).map_err(|error| error.to_string())?;
    let mut run = Command::new(&setup);
    for argument in crate::service::extract_arguments(&out) {
        // As it is: the installer reads the folder to the end of the line, without quotes.
        run.raw_arg(argument);
    }
    let status = run.status().map_err(|error| error.to_string())?;
    let program = out.join("Remvanta.exe");
    if !status.success() || !program.is_file() {
        return Err(format!("the installer gave no program ({status})"));
    }
    Ok(Command::new(program))
}

#[cfg(target_os = "macos")]
fn unpack(bytes: &[u8], trial: &Path) -> Result<Command, String> {
    let (packed, out) = (trial.join("app.tar.gz"), trial.join("program"));
    std::fs::write(&packed, bytes).and_then(|()| std::fs::create_dir(&out)).map_err(|error| error.to_string())?;
    let status = Command::new("/usr/bin/tar").arg("-xzf").arg(&packed).arg("-C").arg(&out).status().map_err(|error| error.to_string())?;
    let app = std::fs::read_dir(&out)
        .ok()
        .and_then(|inside| inside.flatten().map(|entry| entry.path()).find(|path| path.extension().is_some_and(|e| e == "app")));
    let (true, Some(app)) = (status.success(), app) else { return Err(format!("the package gave no app ({status})")) };
    let about = std::fs::read_to_string(app.join("Contents/Info.plist")).unwrap_or_default();
    if !crate::mac::new_enough(&about, &os_info::get().version().to_string()) {
        return Err("it needs a newer version of macOS".into());
    }
    let program =
        std::fs::read_dir(app.join("Contents/MacOS")).ok().and_then(|mut inside| inside.next()?.ok()).ok_or("the app has no program")?;
    Ok(Command::new(program.path()))
}

/// The new version is on the disk before the app starts again as it: a power cut right
/// after must not find half a file.
fn on_the_disk() {
    if let Some(file) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
        let _ = std::fs::File::open(&file).and_then(|file| file.sync_all());
        let _ = file.parent().map(std::fs::File::open).map(|folder| folder.and_then(|folder| folder.sync_all()));
    }
}

async fn look(app: &AppHandle) -> Result<Report, String> {
    let wrong = |error: tauri_plugin_updater::Error| error.to_string();
    // The feed of this system. tauri.conf.json is one for all of them, so it names none.
    let feed = remvanta_engine::update::FEED.parse().map_err(|_| "the feed is not an address".to_owned())?;
    let mut builder = app.updater_builder().endpoints(vec![feed]).map_err(wrong)?;
    // A test run reads its own feed and trusts its own throwaway key. Never in a released app.
    if let Some(feed) = hooks::dev_option("UPDATE_FEED") {
        builder = builder.endpoints(vec![feed.parse().map_err(|_| "the test feed is not an address".to_owned())?]).map_err(wrong)?;
    }
    if let Some(key) = hooks::dev_option("UPDATE_KEY") {
        builder = builder.pubkey(remvanta_engine::update::minisign_key(&key).map_err(|error| error.to_string())?);
    }
    let Some(update) = builder.build().map_err(wrong)?.check().await.map_err(wrong)? else {
        return Ok(Report { state: "current", ..Report::default() });
    };
    let found = Report {
        state: "manual",
        version: update.version.clone(),
        notes: update.body.clone().unwrap_or_default(),
        refused: trial::failed_before(trial::remembered(app.state::<Shell>().state_dir()).as_ref(), &update.version),
        ..Report::default()
    };
    if !can_replace() {
        return Ok(found);
    }
    say(app, Report { state: "downloading", ..found.clone() });
    // The download is refused here when its signature does not fit the key.
    let bytes = update.download(|_, _| {}, || {}).await.map_err(wrong)?;
    if let Ok(mut slot) = app.state::<Updater>().0.lock() {
        slot.ready = Some((update, bytes));
    }
    Ok(Report { state: "ready", ..found })
}

/// The person asked to look now. This always works, whatever the switch says.
#[tauri::command]
pub async fn update_check(app: AppHandle) {
    check(app).await;
}

/// "Restart to update": tries the downloaded version, puts it in place and starts it.
#[tauri::command]
pub fn update_install(app: AppHandle) {
    std::thread::spawn(move || install(&app, false));
}

/// Looks a few seconds after the start and then once a day, while the person's switch for
/// automatic updates is on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let state_dir = app.state::<Shell>().state_dir().to_owned();
    trial::settle(&state_dir, &state_dir, &app.package_info().version.to_string());
    // What is left is about a newer version. The person hears of it also when the app does
    // not look for versions by itself.
    if let Some(tries) = trial::remembered(&state_dir).filter(|tries| tries.tries > 0) {
        say(&app, Report { state: "idle", version: tries.version, refused: true, ..Report::default() });
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(5));
        loop {
            if looks_alone(app.state::<Shell>().settings().automatic_updates, paths::DEV, hooks::dev_option("UPDATE_FEED").is_some()) {
                tauri::async_runtime::block_on(check(app.clone()));
            }
            std::thread::sleep(Duration::from_secs(24 * 60 * 60));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testfolder::TestFolder;

    #[test]
    fn a_report_becomes_the_update_event() {
        let report = Report { state: "ready", version: "0.4.1".into(), notes: "Fixes \"x\".".into(), ..Report::default() };
        let value: serde_json::Value = serde_json::from_str(&event(&report)).expect("json");
        assert_eq!(
            value,
            serde_json::json!({"event": "update", "state": "ready", "version": "0.4.1", "notes": "Fixes \"x\".", "error": "", "refused": false})
        );
    }

    #[test]
    fn only_a_copy_that_was_installed_replaces_itself() {
        assert!(replaceable("linux", false, true, false, false));
        assert!(!replaceable("linux", false, false, false, false), "a program that is not an AppImage");
        assert!(replaceable("windows", false, false, true, false));
        assert!(!replaceable("windows", false, false, false, false), "a portable copy");
        assert!(replaceable("macos", false, false, false, true));
        assert!(!replaceable("macos", false, false, false, false));
        assert!(!replaceable("linux", true, true, true, true), "a development build");
    }

    #[test]
    fn a_development_build_never_asks_the_real_feed_by_itself() {
        assert!(looks_alone(true, false, false));
        assert!(!looks_alone(false, false, false), "the switch is off");
        assert!(!looks_alone(true, true, false), "a development build");
        assert!(looks_alone(true, true, true), "a test with its own feed");
        assert!(!looks_alone(false, true, true));
    }

    #[test]
    fn the_app_trusts_this_projects_update_key_and_feed_and_no_other() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let updater = &config["plugins"]["updater"];
        assert_eq!(updater["pubkey"], remvanta_engine::update::minisign_key(remvanta_engine::update::PUBLIC_KEY).expect("key"));
        assert!(updater.get("endpoints").is_none(), "look() names the feed of this system");
        assert!(updater.get("dangerousInsecureTransportProtocol").is_none());
    }

    #[test]
    fn a_version_is_installed_alone_only_when_allowed_and_nobody_is_connected() {
        let quiet = || Alone { automatic: true, wanted: true, busy: false, may_try: true };
        assert!(installs_alone(&quiet()));
        assert!(!installs_alone(&Alone { wanted: false, ..quiet() }), "the switch is off");
        assert!(!installs_alone(&Alone { automatic: false, ..quiet() }), "updates are only looked for when asked");
        assert!(!installs_alone(&Alone { busy: true, ..quiet() }), "someone is connected");
        assert!(!installs_alone(&Alone { may_try: false, ..quiet() }), "it did not work here a moment ago");
    }

    #[test]
    fn a_trial_is_told_only_once_it_has_the_core() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let (pipe, told) = (Pipe::default(), AtomicBool::new(false));
        let tell = || told.store(true, Ordering::SeqCst);
        let asked = pipe.hold();
        assert!(hold_for_trial(&pipe, true, tell).is_none(), "with nobody asked it comes again later");
        assert!(!told.load(Ordering::SeqCst));
        std::thread::scope(|scope| {
            let press = scope.spawn(|| hold_for_trial(&pipe, false, tell).is_some());
            std::thread::sleep(Duration::from_millis(100));
            assert!(!told.load(Ordering::SeqCst), "an administrator is being asked: nothing is tried yet");
            drop(asked);
            assert!(press.join().unwrap());
        });
        assert!(told.load(Ordering::SeqCst));
    }

    #[test]
    fn the_note_of_a_start_with_nobody_asked_counts_once_and_only_while_fresh() {
        let folder = TestFolder::new("note");
        let now = SystemTime::now;
        assert_eq!(started_again(&folder, now()), None, "no note");
        leave_note(&folder, false).expect("note");
        assert_eq!(started_again(&folder, now()), Some(false), "the start right after");
        assert_eq!(started_again(&folder, now()), None, "the start after that is an ordinary one");
        leave_note(&folder, true).expect("note");
        assert_eq!(started_again(&folder, now()), Some(true), "a window was open, also in a copy that started with the computer");
        std::fs::write(folder.join(NOTE), "0.7.5").expect("note");
        assert_eq!(started_again(&folder, now()), Some(false), "what 0.7.4 leaves behind");
        leave_note(&folder, true).expect("note");
        assert_eq!(started_again(&folder, now() + Duration::from_secs(3600)), None, "an install that never came back");
    }
}
