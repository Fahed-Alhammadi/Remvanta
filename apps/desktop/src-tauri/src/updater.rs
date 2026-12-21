//! Updates, with Tauri's updater: it reads the feed, downloads the new build, checks its
//! signature against this project's key and puts it in place. This file decides when that
//! happens and tells the pages. The app restarts for it when the person asks, or by itself
//! when they allowed that (`installs_alone`) and nobody is connected (ADR 0015).
//!
//! What the pages are told is the `update` event of docs/core-interface.md, with the same
//! states the earlier apps used: `idle`, `checking`, `current`, `downloading`, `ready`
//! (downloaded and checked: offer "Restart to update"), `manual` (a newer version exists
//! and this copy cannot replace itself), `failed`.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::pipe::Pipe;
use crate::shell::Shell;
use crate::{hooks, paths};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub state: &'static str,
    pub version: String,
    pub notes: String,
    pub error: String,
}

/// The report as the event the pages take.
pub fn event(report: &Report) -> String {
    serde_json::json!({"event": "update", "state": report.state, "version": report.version, "notes": report.notes, "error": report.error})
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
pub struct Alone<'a> {
    /// The switch "Update automatically".
    pub automatic: bool,
    /// The switch "Install updates without asking", or what stands in for it.
    pub wanted: bool,
    /// Someone is asking for this computer or connected, either way round.
    pub busy: bool,
    /// The version that waits.
    pub offered: &'a str,
    /// The version this computer last installed by itself.
    pub tried: Option<&'a str>,
}

/// Whether the waiting version is installed now, with nobody asked. Never while someone is
/// connected. A version is tried this way once: if it did not take, the next start would
/// find it waiting again, and the app would restart itself for ever.
pub fn installs_alone(alone: &Alone) -> bool {
    alone.automatic && alone.wanted && !alone.busy && alone.tried != Some(alone.offered)
}

/// The note the app leaves before it installs by itself: the version, in its state folder.
/// The copy that starts next reads it and shows no window; the Windows installer sees it
/// and shows none either.
const NOTE: &str = "update-alone";
const TRIED: &str = "update-alone.tried";
/// A note older than this is from an install that never started the app again.
const NOTE_LIFE: Duration = Duration::from_secs(10 * 60);

pub fn leave_note(state_dir: &Path, version: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(state_dir.join(NOTE), version)
}

/// Whether this start follows an install the app did by itself a moment ago. The note is
/// put away as "tried", whatever its age, so it counts once.
pub fn started_after_alone(state_dir: &Path, now: SystemTime) -> bool {
    let note = state_dir.join(NOTE);
    let Ok(written) = std::fs::metadata(&note).and_then(|data| data.modified()) else { return false };
    let _ = std::fs::rename(&note, state_dir.join(TRIED));
    now.duration_since(written).is_ok_and(|age| age < NOTE_LIFE)
}

/// The version this computer last installed by itself, if any.
pub fn tried(state_dir: &Path) -> Option<String> {
    let read = |name: &str| std::fs::read_to_string(state_dir.join(name)).ok().map(|text| text.trim().to_owned());
    read(NOTE).or_else(|| read(TRIED)).filter(|version| !version.is_empty())
}

/// Whether this running copy can replace itself. (A test run says so itself.)
fn can_replace() -> bool {
    let program = std::env::current_exe().unwrap_or_default();
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from).is_some_and(|file| file.is_file());
    let uninstaller = program.parent().is_some_and(|folder| folder.join("uninstall.exe").is_file());
    let bundle = program.to_string_lossy().contains(".app/Contents/MacOS/");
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
        if slot.ready.is_some() {
            let again = event(&slot.last);
            drop(slot);
            let _ = app.emit("core", again);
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
/// Called when a version becomes ready, when the last session ends and when the person
/// turns the switch on.
pub fn install_if_alone(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let Some(offered) = app.state::<Updater>().0.lock().ok().and_then(|slot| slot.ready.as_ref().map(|(update, _)| update.version.clone()))
    else {
        return;
    };
    let tried = tried(shell.state_dir());
    let alone = Alone {
        automatic: shell.settings().automatic_updates,
        wanted: shell.installs_alone(),
        busy: app.state::<Pipe>().busy(),
        offered: &offered,
        tried: tried.as_deref(),
    };
    if !installs_alone(&alone) {
        return;
    }
    if let Err(error) = leave_note(shell.state_dir(), &offered) {
        remvanta_engine::note(&format!("update: version {offered} is not installed by itself, no note could be left: {error}"));
        return;
    }
    remvanta_engine::note(&format!("update: installing version {offered} with nobody asked, then starting again without a window"));
    install(app, true);
    // Still here: it could not be installed. The note is put away, so the next start shows
    // its window as usual, and this version is not tried alone again.
    let _ = std::fs::rename(shell.state_dir().join(NOTE), shell.state_dir().join(TRIED));
}

/// Whether the app starts again right after a version was put in place. One that went in
/// with nobody asked waits while someone is connected: putting it in place takes seconds,
/// and a session may have begun in them.
pub fn restarts_now(alone: bool, busy: bool) -> bool {
    !alone || !busy
}

/// Puts the downloaded version in place and starts it. (On Windows the installer ends this
/// program itself, so nothing after `install` runs there.)
fn install(app: &AppHandle, alone: bool) {
    let ready = app.state::<Updater>().0.lock().ok().and_then(|mut slot| slot.ready.take());
    let Some((update, bytes)) = ready else { return };
    match update.install(bytes) {
        Ok(()) => {
            if !restarts_now(alone, app.state::<Pipe>().busy()) {
                remvanta_engine::note("update: the new version is in place; starting again when nobody is connected");
                while !restarts_now(alone, app.state::<Pipe>().busy()) {
                    std::thread::sleep(Duration::from_secs(2));
                }
                // The note is written again: the next start reads it only while it is fresh.
                let _ = leave_note(app.state::<Shell>().state_dir(), &update.version);
            }
            app.restart()
        }
        Err(error) => {
            remvanta_engine::note(&format!("update: version {} could not be installed: {error}", update.version));
            say(app, Report { state: "failed", version: update.version.clone(), error: error.to_string(), ..Report::default() });
        }
    }
}

async fn look(app: &AppHandle) -> Result<Report, String> {
    let wrong = |error: tauri_plugin_updater::Error| error.to_string();
    let mut builder = app.updater_builder();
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
    let found =
        Report { state: "manual", version: update.version.clone(), notes: update.body.clone().unwrap_or_default(), error: String::new() };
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

/// "Restart to update": puts the downloaded version in place and starts it.
#[tauri::command]
pub fn update_install(app: AppHandle) {
    install(&app, false);
}

/// Looks a few seconds after the start and then once a day, while the person's switch for
/// automatic updates is on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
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

    #[test]
    fn a_version_put_in_place_alone_waits_with_its_restart_while_someone_is_connected() {
        assert!(restarts_now(true, false));
        assert!(!restarts_now(true, true), "someone connected while it was being put in place");
        assert!(restarts_now(false, true), "a person pressed the button: that is their call");
    }

    #[test]
    fn a_report_becomes_the_update_event() {
        let report = Report { state: "ready", version: "0.4.1".into(), notes: "Fixes \"x\".".into(), error: String::new() };
        let value: serde_json::Value = serde_json::from_str(&event(&report)).expect("json");
        assert_eq!(
            value,
            serde_json::json!({"event": "update", "state": "ready", "version": "0.4.1", "notes": "Fixes \"x\".", "error": ""})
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
        assert_eq!(updater["endpoints"], serde_json::json!([remvanta_engine::update::FEED]));
        assert!(updater.get("dangerousInsecureTransportProtocol").is_none());
    }

    /// The Mac app before 0.4.0 updates itself with Sparkle. Sparkle's release tool signs a
    /// build only when the app inside carries this key, and an unsigned build is refused.
    #[test]
    fn the_mac_bundle_carries_the_update_key_for_the_feed_of_older_mac_apps() {
        // Without the spaces and line ends: a checkout on Windows may end its lines differently.
        let plist: String = include_str!("../Info.plist").split_whitespace().collect();
        let wanted = format!("<key>SUPublicEDKey</key><string>{}</string>", remvanta_engine::update::PUBLIC_KEY);
        assert!(plist.contains(&wanted), "Info.plist has no SUPublicEDKey with this project's update key");
    }

    #[test]
    fn a_version_is_installed_alone_only_when_allowed_and_nobody_is_connected() {
        let quiet = Alone { automatic: true, wanted: true, busy: false, offered: "0.4.1", tried: None };
        assert!(installs_alone(&quiet));
        assert!(!installs_alone(&Alone { wanted: false, ..quiet }), "the switch is off");
        assert!(!installs_alone(&Alone { automatic: false, ..quiet }), "updates are only looked for when asked");
        assert!(!installs_alone(&Alone { busy: true, ..quiet }), "someone is connected");
    }

    #[test]
    fn a_version_that_was_tried_alone_once_is_not_tried_alone_again() {
        let again = Alone { automatic: true, wanted: true, busy: false, offered: "0.4.1", tried: Some("0.4.1") };
        assert!(!installs_alone(&again), "else a version that does not take would restart the app for ever");
        assert!(installs_alone(&Alone { tried: Some("0.4.0"), ..again }), "a newer one is tried");
    }

    #[test]
    fn the_note_of_an_install_done_alone_counts_once_and_only_while_fresh() {
        let folder = std::env::temp_dir().join(format!("remvanta-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        assert!(!started_after_alone(&folder, SystemTime::now()), "no note");
        assert_eq!(tried(&folder), None);
        leave_note(&folder, "0.4.1").expect("note");
        assert_eq!(tried(&folder).as_deref(), Some("0.4.1"));
        assert!(started_after_alone(&folder, SystemTime::now()), "the start right after");
        assert!(!started_after_alone(&folder, SystemTime::now()), "the start after that shows its window again");
        assert_eq!(tried(&folder).as_deref(), Some("0.4.1"), "what was tried is remembered");
        leave_note(&folder, "0.4.2").expect("note");
        assert!(!started_after_alone(&folder, SystemTime::now() + Duration::from_secs(3600)), "an install that never came back");
        assert_eq!(tried(&folder).as_deref(), Some("0.4.2"));
        let _ = std::fs::remove_dir_all(&folder);
    }
}
