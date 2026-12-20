//! Updates, with Tauri's updater: it reads the feed, downloads the new build, checks its
//! signature against this project's key and puts it in place. This file decides when that
//! happens and tells the pages. Nothing here restarts the app unless the person asks.
//!
//! What the pages are told is the `update` event of docs/core-interface.md, with the same
//! states the earlier apps used: `idle`, `checking`, `current`, `downloading`, `ready`
//! (downloaded and checked: offer "Restart to update"), `manual` (a newer version exists
//! and this copy cannot replace itself), `failed`.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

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

/// Whether this running copy can replace itself. (A test run says so itself.)
fn can_replace() -> bool {
    let program = std::env::current_exe().unwrap_or_default();
    let appimage = std::env::var_os("APPIMAGE").map(PathBuf::from).is_some_and(|file| file.is_file());
    if hooks::dev_option("UPDATE_FEED").is_some() {
        return appimage;
    }
    let uninstaller = program.parent().is_some_and(|folder| folder.join("uninstall.exe").is_file());
    let bundle = program.to_string_lossy().contains(".app/Contents/MacOS/");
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
    let ready = app.state::<Updater>().0.lock().ok().and_then(|mut slot| slot.ready.take());
    let Some((update, bytes)) = ready else { return };
    match update.install(bytes) {
        Ok(()) => app.restart(),
        Err(error) => say(&app, Report { state: "failed", version: update.version.clone(), error: error.to_string(), ..Report::default() }),
    }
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
}
