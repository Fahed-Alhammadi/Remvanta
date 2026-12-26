//! How this computer stands, worked out in one place: who shares it, whether it can be reached
//! and what is missing. The window, the menu of the tray, the entry that starts the app with the
//! computer, the rule for updates and the question whether this app shares the computer at all
//! read it here, so that they never say different things.
//!
//! The upper part only decides, and is tested on every system. The lower part looks: every few
//! seconds, and at once when the core says something new.

use std::path::Path;
use std::time::{Duration, Instant};

use remvanta_engine::{Asking, Uuid};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::pipe::Pipe;
use crate::service::{self, Status};
use crate::shell::Shell;
use crate::tray::{self, Tray};
use crate::{autostart, updater};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Not known yet.
    #[default]
    Starting,
    NotAdded,
    Asking,
    Connected,
    NotConnected,
    /// The server does not accept this computer any more.
    Removed,
    /// The service that shares this computer does not run.
    ServiceStopped,
    /// The service runs, and what is on the screen now cannot be shared.
    NoScreen,
}

/// Whether this computer can be reached after a restart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AfterRestart {
    Yes,
    /// Once somebody has signed in.
    SignedIn,
    #[default]
    No,
}

/// What the window is told. The names are the page's (`Standing` in src/bridge.ts).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Standing {
    pub kind: Kind,
    /// Of what really shares this computer. Before it is added, `server` is the last one known.
    pub name: String,
    pub server: String,
    /// The service shares this computer, not this app.
    pub by_service: bool,
    pub online: bool,
    /// People may connect with nobody here.
    pub access: bool,
    /// The switch for files. None: a service from before it does not say.
    pub files: Option<bool>,
    pub after_restart: AfterRestart,
    pub asking: Option<Asking>,
    /// Why the service was not added the last time.
    pub problem: String,
    /// Who is connected right now.
    pub connected: Vec<String>,
    /// Empty when there is no service, or when it has said nothing yet.
    pub service_version: String,
    pub can_have_service: bool,
    /// Why not: `mac`, `wayland`, `no_systemd` or `no_pkexec`.
    pub no_service_why: &'static str,
    /// `setup` while the service is being set up, `asked` while an administrator is asked for something else.
    pub busy: &'static str,
    /// Others can reach this computer in some way, so the app starts with it. None: not known yet.
    #[serde(skip)]
    pub reached: Option<bool>,
    /// This app shares the computer, and it is used with nobody at it to press a button.
    #[serde(skip)]
    pub far: bool,
    /// Its port for direct connections is open.
    #[serde(skip)]
    pub by_address: bool,
}

/// What this app's own core last said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    pub enrolled: bool,
    /// Which computer it is for its server.
    pub device_id: Option<Uuid>,
    /// The server says that the service took this app's place: nobody can connect to the app. None: it
    /// did not say, which is not a no.
    pub app_only: Option<bool>,
    /// That word is from before the hand-over. A no counts again from the next connection on.
    pub old_word: bool,
    pub name: String,
    pub server: String,
    pub online: bool,
    pub unattended: bool,
    pub files: bool,
    pub refused: String,
    pub asking: Option<Asking>,
    /// Its direct connections are turned on, whether or not they work right now. None until the
    /// core has said so, which it does right after its first state.
    pub direct: Option<bool>,
    /// Others can reach it by the computer's address right now.
    pub listening: bool,
    /// An older version kept the sign-in of a person.
    pub signed_in: bool,
    /// The server has said who that person is.
    pub user_known: bool,
}

impl App {
    /// Whether others reach this computer through the app at all: then it starts with the computer.
    fn reached(&self) -> Option<bool> {
        if self.enrolled { Some(true) } else { self.direct }
    }

    /// Whether it is used with nobody at it to press a button.
    fn far(&self) -> bool {
        self.unattended || self.direct == Some(true)
    }
}

/// Whether the service runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Runs,
    /// Not for a moment: it is on its way at the start of the computer, or puts an update in place.
    Away,
    Stopped,
}

/// The service as this app sees it from outside.
#[derive(Debug, Clone, PartialEq)]
pub struct Service {
    pub life: Life,
    /// It starts with the computer.
    pub starts: bool,
    pub status: Option<Status>,
}

/// Everything the standing is worked out from.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// None until this app's core has said something.
    pub app: Option<App>,
    /// None where no service is set up.
    pub service: Option<Service>,
    /// This app is the one that shares the computer (`app_shares`).
    pub shares: bool,
    /// The service took this app's place on the server (`note_after`). Whatever the app says, nobody can
    /// connect to it through the server.
    pub handed_over: bool,
    /// The app starts when its person signs in.
    pub starts: bool,
    /// Why this computer cannot have the service, or empty.
    pub lacks: &'static str,
    /// Who is connected to this app.
    pub connected: Vec<String>,
}

/// A status counts once its helper has said how it stands. A new helper first writes one without a
/// version, which says "not added" of a computer that is added.
fn known(status: Option<&Status>) -> Option<&Status> {
    status.filter(|status| !status.version.is_empty())
}

/// Whether this app shares the computer, or leaves that to the service. A service that is only set
/// up shares nothing, so the app must go on. `noted`: when the service last said how it stood, it
/// shared the computer, or the app was handed over to it. That is what counts while it says nothing.
pub fn app_shares(installed: bool, status: Option<&Status>, noted: bool) -> bool {
    match known(status) {
        _ if !installed => true,
        Some(status) => !serves(status),
        None => !noted,
    }
}

/// Whether a service that says this is reached by others, in one way or the other.
fn serves(status: &Status) -> bool {
    status.enrolled || status.direct.as_ref().is_some_and(|direct| direct.enabled)
}

pub fn stand(facts: &Facts) -> Standing {
    let status = facts.service.as_ref().and_then(|service| service.status.as_ref());
    let said = known(status);
    let runs = facts.service.as_ref().is_some_and(|service| service.life == Life::Runs);
    let base = Standing {
        service_version: said.map(|status| status.version.clone()).unwrap_or_default(),
        can_have_service: facts.lacks.is_empty() && (facts.shares || said.is_some_and(|status| !status.enrolled)),
        no_service_why: if facts.shares { facts.lacks } else { "" },
        ..Standing::default()
    };
    // The code must be seen, whatever else is so. A service that stopped left its last word behind.
    if runs
        && let Some(status) = status
        && let Some(asking) = &status.asking
    {
        let app = facts.app.as_ref().filter(|_| facts.shares);
        return Standing {
            kind: Kind::Asking,
            name: status.name.clone(),
            server: asking.server.clone(),
            by_service: true,
            access: status.unattended,
            files: status.files,
            asking: Some(asking.clone()),
            // Until the yes the app goes on with what it does.
            reached: if facts.shares { app.and_then(App::reached) } else { Some(true) },
            far: app.is_some_and(App::far),
            by_address: app.is_some_and(|app| app.listening),
            connected: facts.connected.clone(),
            ..base
        };
    }
    if !facts.shares {
        return by_service(facts, base);
    }
    let Some(app) = &facts.app else { return base };
    if !app.enrolled && app.asking.is_none() && facts.service.is_some() && said.is_none() {
        // Somebody set the service up, and it may well share this computer.
        return by_service(facts, base);
    }
    if facts.handed_over && app.asking.is_none() {
        let theirs = match &facts.service {
            // Both entries are gone from the server: there is nothing to repair.
            None if !app.refused.is_empty() => None,
            // A service that was set up again could not share this computer: there the app asks.
            None if !facts.lacks.is_empty() => Some(Standing { kind: Kind::NotAdded, ..base.clone() }),
            // It left with the app, or by an administrator's hand. What it was is still on this computer.
            None => Some(Standing { kind: Kind::ServiceStopped, by_service: true, no_service_why: "", ..base.clone() }),
            // It is on no server, and could not share this screen: there the app asks.
            Some(service) if service.life == Life::Runs && facts.lacks == "wayland" => {
                Some(Standing { kind: Kind::NotAdded, ..base.clone() })
            }
            Some(_) => Some(by_service(facts, base.clone())),
        };
        if let Some(theirs) = theirs {
            let or = |theirs: String, own: &str| if theirs.is_empty() { own.to_owned() } else { theirs };
            return Standing {
                name: or(theirs.name, &app.name),
                server: or(theirs.server, &app.server),
                connected: facts.connected.clone(),
                // The app is where this is noticed and repaired.
                reached: Some(true),
                far: app.far(),
                by_address: app.listening,
                ..theirs
            };
        }
    }
    let kind = match app {
        App { asking: Some(_), .. } => Kind::Asking,
        App { enrolled: false, .. } => Kind::NotAdded,
        App { refused, .. } if !refused.is_empty() => Kind::Removed,
        App { online: true, .. } => Kind::Connected,
        _ => Kind::NotConnected,
    };
    let last_server = said.map(|status| status.server.as_str()).filter(|_| app.server.is_empty()).unwrap_or(&app.server);
    Standing {
        kind,
        name: app.name.clone(),
        server: app.asking.as_ref().map_or(last_server, |asking| &asking.server).to_owned(),
        online: app.online,
        access: app.unattended,
        files: Some(app.files),
        after_restart: if app.enrolled && facts.starts { AfterRestart::SignedIn } else { AfterRestart::No },
        asking: app.asking.clone(),
        // Also under "Add this PC again", where the service may have asked in vain.
        problem: said.filter(|_| matches!(kind, Kind::NotAdded | Kind::Removed)).map(|status| status.problem.clone()).unwrap_or_default(),
        connected: facts.connected.clone(),
        reached: app.reached(),
        far: app.far(),
        by_address: app.listening,
        ..base
    }
}

/// The service shares this computer, or is the only one that can say whether it does.
fn by_service(facts: &Facts, base: Standing) -> Standing {
    let Some(service) = &facts.service else { return base };
    let nothing = Status::default();
    let status = service.status.as_ref().unwrap_or(&nothing);
    let said = known(Some(status));
    let runs = service.life == Life::Runs;
    // While it says nothing, the mark speaks for it: without one this app would share.
    let added = said.map_or(!facts.shares, |status| status.enrolled);
    let kind = match service.life {
        // Its file still says "online" then.
        Life::Stopped => Kind::ServiceStopped,
        Life::Away => Kind::Starting,
        Life::Runs if status.no_screen && (added || said.is_none()) => Kind::NoScreen,
        Life::Runs if said.is_none() => Kind::Starting,
        Life::Runs if !added => Kind::NotAdded,
        Life::Runs if status.online => Kind::Connected,
        Life::Runs if !status.removed.is_empty() => Kind::Removed,
        Life::Runs => Kind::NotConnected,
    };
    Standing {
        kind,
        name: status.name.clone(),
        server: status.server.clone(),
        by_service: true,
        online: kind == Kind::Connected,
        access: status.unattended,
        files: status.files,
        after_restart: if runs && service.starts && added && status.removed.is_empty() { AfterRestart::Yes } else { AfterRestart::No },
        problem: if kind == Kind::Connected { String::new() } else { status.problem.clone() },
        connected: if runs { status.connected.clone() } else { Vec::new() },
        no_service_why: "",
        // The app is where a stopped service is noticed and repaired, and it updates itself only
        // while it runs. While nothing is known the entry stays as it is.
        reached: (said.is_some() || !facts.shares).then_some(true),
        by_address: runs && status.direct.as_ref().is_some_and(|direct| direct.listening),
        ..base
    }
}

/// The note in the app's own folder that the service shares this computer.
const MARK: &str = "service-shares";

fn marked(folder: &Path) -> bool {
    folder.join(MARK).exists()
}

/// The note that the service took this app's place on the server: the id the app has there. Another id is
/// another enrollment, which it says nothing about. The word behind it: the server itself has said so.
const HANDED: &str = "handed-over";
const SAID: &str = " server";

/// What the notes say while nobody else does.
pub fn noted(folder: &Path) -> bool {
    marked(folder) || was_handed_over(folder)
}

pub fn was_handed_over(folder: &Path) -> bool {
    folder.join(HANDED).exists()
}

/// The service has just taken this app's place.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))] // a Mac has no service
pub fn note_hand_over(folder: &Path, id: Option<Uuid>) {
    if let Some(id) = id {
        write_note(folder, HANDED, Some(&id.to_string()));
    }
}

/// What the note says after the app's core has said this; None: there is none. A server from before 0.11
/// never says `app_only`, so its silence takes away only what a server said before. A no in so many words
/// takes away every note.
fn note_after(note: Option<&str>, app: &App) -> Option<String> {
    let id = app.device_id?.to_string();
    let by_server = format!("{id}{SAID}");
    match note.map(str::trim) {
        _ if app.app_only == Some(true) => Some(by_server),
        _ if app.app_only == Some(false) && app.online && !app.old_word => None,
        Some(note) if note == by_server => (!app.online).then_some(by_server),
        Some(note) if note == id => Some(id),
        _ => None,
    }
}

/// Keeps that note, and says whether this app was handed over. The note is read before the app is asked: one
/// that is written in between is not judged by an older word.
fn keep_handed_over(folder: &Path, app: impl FnOnce() -> Option<App>) -> bool {
    let note = std::fs::read_to_string(folder.join(HANDED)).ok();
    let Some(app) = app() else { return note.is_some() };
    let now = note_after(note.as_deref(), &app);
    if now.as_deref() != note.as_deref().map(str::trim) {
        write_note(folder, HANDED, now.as_deref());
    }
    now.is_some()
}

/// Whether the service is gone after its server had refused it. A server from before 0.11 then lets people
/// connect to the app again and does not say so. `refused`: what the service said last.
fn left_refused(refused: &mut bool, service: Option<&Service>) -> bool {
    let Some(service) = service else { return std::mem::take(refused) };
    if let Some(status) = known(service.status.as_ref()) {
        *refused = !status.removed.is_empty();
    }
    false
}

fn write_note(folder: &Path, name: &str, text: Option<&str>) {
    let file = folder.join(name);
    let done = text.map_or_else(|| std::fs::remove_file(&file), |text| std::fs::write(&file, text));
    if let Err(error) = done {
        remvanta_engine::note(&format!("the note about the service could not be changed: {error}"));
    }
}

/// Keeps the note as the service last said it. A service that says nothing changes nothing.
fn keep_mark(folder: &Path, installed: bool, status: Option<&Status>) {
    let wanted = match known(status) {
        _ if !installed => false,
        Some(status) => serves(status),
        None => return,
    };
    if wanted != marked(folder) {
        write_note(folder, MARK, wanted.then_some(""));
    }
}

/// How long a service may be away before it counts as stopped. The system starts it again five
/// seconds after it ended, as it does for its own update.
const AWAY: Duration = Duration::from_secs(12);

fn life(runs: bool, away: &mut Option<Instant>, now: Instant) -> Life {
    if runs {
        *away = None;
        return Life::Runs;
    }
    if now.duration_since(*away.get_or_insert(now)) < AWAY { Life::Away } else { Life::Stopped }
}

// ---------------------------------------------------------------- looking

/// How often the service is looked at. It cannot tell the app that something changed.
const EVERY: Duration = Duration::from_secs(3);

/// Looks for as long as the app runs. All that follows from how the computer stands is done on
/// this one thread: the core's own must stay free, and so must the window's.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    let Some(news) = app.state::<Shell>().news() else { return };
    std::thread::spawn(move || {
        let mut eyes = Eyes::default();
        loop {
            eyes.look(&app);
            let _ = news.recv_timeout(EVERY);
            while news.try_recv().is_ok() {}
        }
    });
}

#[derive(Default)]
struct Eyes {
    /// Since when the service has not run.
    away: Option<Instant>,
    /// The service's server refused it when it last said how it stands.
    refused: bool,
    signed_out: bool,
}

impl Eyes {
    fn look(&mut self, app: &AppHandle) {
        let (shell, pipe) = (app.state::<Shell>(), app.state::<Pipe>());
        let service = service::seen().map(|seen| Service {
            life: life(seen.runs, &mut self.away, Instant::now()),
            starts: seen.starts,
            status: seen.status,
        });
        let status = service.as_ref().and_then(|service| service.status.as_ref());
        keep_mark(shell.state_dir(), service.is_some(), status);
        if left_refused(&mut self.refused, service.as_ref()) && was_handed_over(shell.state_dir()) {
            // A newer server says it again.
            write_note(shell.state_dir(), HANDED, None);
        }
        let handed_over = keep_handed_over(shell.state_dir(), || pipe.said());
        let shares = app_shares(service.is_some(), status, marked(shell.state_dir()) || handed_over);
        pipe.host_as(app, shares);
        let now = stand(&Facts {
            app: pipe.said(),
            handed_over,
            service,
            shares,
            starts: shell.settings().start_with_computer && autostart::supported(),
            lacks: service::lacks(),
            connected: pipe.guests(),
        });
        let now = Standing { busy: shell.busy(), ..now };
        let before = shell.stands(now.clone());
        if before != now {
            let _ = app.emit("standing", &now);
            shell.start_up();
            // A trial has the line of the tray for itself.
            if !pipe.is_over() {
                let (handle, line) = (app.clone(), tray::status(&now));
                let _ = app.run_on_main_thread(move || {
                    if let Some(tray) = handle.try_state::<Tray>() {
                        tray.say(line);
                    }
                });
            }
            if before.service_version != now.service_version && !now.service_version.is_empty() {
                // The service may have just shown that a version works which waits here.
                let app = app.clone();
                std::thread::spawn(move || updater::install_if_alone(&app));
            }
        }
        // A computer that is only used from far needs no person's sign-in. The server must hear
        // that it is over, so this waits until it answers.
        let sign_in = pipe.said().is_some_and(|said| said.signed_in && (said.online || said.user_known));
        if sign_in && !self.signed_out && !pipe.busy() && pipe.send(remvanta_engine::Command::SignOut) {
            self.signed_out = true;
            remvanta_engine::note("the sign-in of a person that an older version kept is ended");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::direct::DirectStatus;

    /// The app is added, connected and shares the computer.
    fn app() -> App {
        App {
            enrolled: true,
            name: "Den".into(),
            server: "https://r.example".into(),
            online: true,
            unattended: true,
            files: true,
            direct: Some(false),
            ..App::default()
        }
    }

    fn not_added() -> App {
        App { direct: Some(false), files: true, ..App::default() }
    }

    /// The service says that it shares the computer.
    fn added() -> Status {
        Status {
            version: "0.11.0".into(),
            enrolled: true,
            name: "Den PC".into(),
            server: "https://s.example".into(),
            online: true,
            unattended: true,
            files: Some(true),
            ..Status::default()
        }
    }

    /// Set up, and on no server.
    fn set_up() -> Status {
        Status { version: "0.11.0".into(), files: Some(true), ..Status::default() }
    }

    fn service(life: Life, status: Option<Status>) -> Option<Service> {
        Some(Service { life, starts: true, status })
    }

    /// The standing as the app works it out, with the question who shares the computer.
    fn standing(app: Option<App>, service: Option<Service>, mark: bool) -> Standing {
        let status = service.as_ref().and_then(|service| service.status.as_ref());
        let shares = app_shares(service.is_some(), status, mark);
        stand(&Facts { app, service, shares, starts: true, ..Facts::default() })
    }

    /// The same for an app whose place the service took.
    fn handed(app: Option<App>, service: Option<Service>, lacks: &'static str) -> Standing {
        let status = service.as_ref().and_then(|service| service.status.as_ref());
        let shares = app_shares(service.is_some(), status, true);
        stand(&Facts { app, service, shares, handed_over: true, starts: true, lacks, ..Facts::default() })
    }

    #[test]
    fn the_app_shares_until_the_service_really_does() {
        let direct = |enabled| Status { direct: Some(DirectStatus { enabled, ..DirectStatus::default() }), ..set_up() };
        for (installed, status, mark, shares, why) in [
            (false, None, false, true, "no service"),
            (false, Some(added()), true, true, "it is gone, and left its last word behind"),
            (true, Some(added()), false, false, "it is added"),
            (true, Some(Status { online: false, ..added() }), false, false, "added, and the server is away"),
            (true, Some(set_up()), false, true, "it was set up and never added"),
            (true, Some(set_up()), true, true, "it was added once and says that it is not any more"),
            (true, Some(direct(true)), false, false, "it is reached by its address"),
            (true, Some(direct(false)), false, true, "that is turned off"),
            (true, None, false, true, "it has never said anything"),
            (true, None, true, false, "the computer has just started"),
            (true, Some(Status::default()), true, false, "its helper has just started, or the app was handed over"),
            (true, Some(Status::default()), false, true, "the same, where it was never added"),
        ] {
            assert_eq!(app_shares(installed, status.as_ref(), mark), shares, "{why}");
        }
    }

    #[test]
    fn the_note_about_the_service_follows_only_what_it_says() {
        let folder = std::env::temp_dir().join(format!("remvanta-mark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        keep_mark(&folder, true, Some(&set_up()));
        assert!(!marked(&folder));
        keep_mark(&folder, true, Some(&added()));
        assert!(marked(&folder));
        keep_mark(&folder, true, Some(&Status::default()));
        keep_mark(&folder, true, None);
        assert!(marked(&folder), "a helper that has just started says nothing");
        keep_mark(&folder, true, Some(&set_up()));
        assert!(!marked(&folder));
        keep_mark(&folder, true, Some(&added()));
        keep_mark(&folder, false, Some(&added()));
        assert!(!marked(&folder), "the service is gone");
        // Whatever makes the service the one that shares also leaves the note: else the app would
        // share for a moment each time the helper starts again.
        let by_address = Status { direct: Some(DirectStatus { enabled: true, ..DirectStatus::default() }), ..set_up() };
        for status in [added(), by_address, set_up()] {
            keep_mark(&folder, true, Some(&status));
            let shares = app_shares(true, Some(&status), marked(&folder));
            assert_eq!(app_shares(true, Some(&Status::default()), marked(&folder)), shares, "{status:?}");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_note_of_a_hand_over_belongs_to_one_enrollment() {
        let folder = std::env::temp_dir().join(format!("remvanta-handed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let id = |id: u128| Some(Uuid::from_u128(id));
        let one = App { device_id: id(1), ..app() };
        let keep = |app: &App| keep_handed_over(&folder, || Some(app.clone()));
        assert!(!keep(&one) && !noted(&folder));
        note_hand_over(&folder, id(1));
        assert!(noted(&folder) && keep_handed_over(&folder, || None), "the core has said nothing yet");
        assert!(keep(&one), "a server from before 0.11 does not say it");
        assert!(keep(&App { app_only: Some(true), ..one.clone() }));
        assert!(keep(&App { online: false, ..one.clone() }), "after a start, until it is connected");
        assert!(keep(&App { online: false, refused: "removed".into(), ..one.clone() }));
        assert!(!keep(&one), "the server had said it, and says now that people can connect to the app again");
        assert!(!noted(&folder));
        assert!(keep(&App { app_only: Some(true), ..one.clone() }), "from the server alone");
        assert!(!keep(&App { device_id: id(2), online: false, ..one.clone() }), "it was added anew");
        note_hand_over(&folder, id(1));
        assert!(!keep(&not_added()) && !noted(&folder), "it is on no server");
        // The server was older at the hand-over and is a new one now.
        let no = App { app_only: Some(false), ..one.clone() };
        note_hand_over(&folder, id(1));
        assert!(keep(&App { old_word: true, ..no.clone() }), "it said that before the hand-over");
        assert!(keep(&App { online: false, ..no.clone() }), "it may say something else when it is back");
        assert!(!keep(&no) && !noted(&folder), "people can connect to the app again");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_service_that_was_removed_and_is_gone_leaves_no_note() {
        let refused = Status { online: false, removed: "unknown".into(), ..added() };
        let mut last = false;
        let mut left = |service: Option<Service>| left_refused(&mut last, service.as_ref());
        assert!(!left(service(Life::Runs, Some(refused.clone()))), "it is there still");
        assert!(!left(service(Life::Away, Some(Status::default()))), "its helper starts again");
        assert!(left(None));
        assert!(!left(None), "only once");
        left(service(Life::Runs, Some(refused)));
        assert!(!left(service(Life::Runs, Some(added()))), "the server takes it again");
        assert!(!left(None), "an administrator took a service away that worked");
    }

    #[test]
    fn why_the_service_was_not_added_is_kept_for_a_computer_that_was_removed() {
        let failed = Status { problem: "The request was rejected.".into(), ..set_up() };
        let refused = App { online: false, refused: "removed".into(), ..app() };
        let now = standing(Some(refused), service(Life::Runs, Some(failed.clone())), false);
        assert_eq!((now.kind, now.by_service, now.problem.as_str()), (Kind::Removed, false, "The request was rejected."));
        assert_eq!(standing(Some(app()), service(Life::Runs, Some(failed)), false).problem, "", "the app is connected");
    }

    #[test]
    fn an_app_whose_place_the_service_took_never_says_that_it_can_be_reached() {
        for app in [app(), App { online: false, ..app() }] {
            // The service left with the app, which was installed again.
            let now = handed(Some(app.clone()), None, "");
            assert_eq!((now.kind, now.by_service, now.online, now.access), (Kind::ServiceStopped, true, false, false));
            assert_eq!((now.name.as_str(), now.server.as_str()), ("Den", "https://r.example"));
            assert_eq!((now.after_restart, now.reached), (AfterRestart::No, Some(true)));
            // It could not be set up again, or not share this screen: only the app can ask.
            for lacks in ["wayland", "no_systemd", "no_pkexec"] {
                let now = handed(Some(app.clone()), None, lacks);
                assert_eq!((now.kind, now.by_service, now.no_service_why), (Kind::NotAdded, false, lacks));
                assert_eq!((now.can_have_service, now.online, now.server.as_str()), (false, false, "https://r.example"));
            }
            // It is there again, or was set up by hand, and is on no server.
            let now = handed(Some(app.clone()), service(Life::Runs, Some(set_up())), "");
            assert_eq!((now.kind, now.by_service, now.can_have_service), (Kind::NotAdded, true, true));
            assert_eq!(now.server, "https://r.example", "the last one known fills the field");
            let now = handed(Some(app.clone()), service(Life::Stopped, Some(set_up())), "");
            assert_eq!((now.kind, now.by_service), (Kind::ServiceStopped, true));
            // With Wayland it could not ask, so the app does.
            let now = handed(Some(app.clone()), service(Life::Runs, Some(set_up())), "wayland");
            assert_eq!((now.kind, now.by_service, now.no_service_why), (Kind::NotAdded, false, "wayland"));
            // Its helper says nothing: it has just started, or a Wayland session is in front.
            for status in [None, Some(Status::default())] {
                assert_eq!(handed(Some(app.clone()), service(Life::Runs, status), "").kind, Kind::Starting);
            }
            let dark = Status { no_screen: true, ..Status::default() };
            assert_eq!(handed(Some(app.clone()), service(Life::Runs, Some(dark)), "wayland").kind, Kind::NoScreen);
            // And where all is well the service is what is shown.
            assert_eq!(handed(Some(app), service(Life::Runs, Some(added())), "").kind, Kind::Connected);
        }
        // The server removed both entries: this app can ask again.
        let refused = App { online: false, refused: "removed".into(), ..app() };
        let now = handed(Some(refused.clone()), None, "");
        assert_eq!((now.kind, now.by_service), (Kind::Removed, false));
        assert_eq!(handed(Some(refused), service(Life::Runs, Some(set_up())), "").kind, Kind::NotAdded);
        let asking = Asking { server: "https://new.example".into(), code: "123 456".into(), confirm: false, request: String::new() };
        let now = handed(Some(App { asking: Some(asking), ..app() }), None, "");
        assert_eq!((now.kind, now.by_service), (Kind::Asking, false));
        assert_eq!(handed(None, None, "").kind, Kind::Starting);
    }

    #[test]
    fn a_service_that_restarts_for_a_moment_has_not_stopped() {
        let (mut away, start) = (None, Instant::now());
        let at = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(life(true, &mut away, at(0)), Life::Runs);
        assert_eq!(life(false, &mut away, at(3)), Life::Away);
        assert_eq!(life(false, &mut away, at(9)), Life::Away);
        assert_eq!(life(true, &mut away, at(12)), Life::Runs);
        assert_eq!(life(false, &mut away, at(18)), Life::Away, "counted anew");
        assert_eq!(life(false, &mut away, at(31)), Life::Stopped);
    }

    #[test]
    fn a_computer_without_the_service() {
        let kind = |app| standing(app, None, false).kind;
        assert_eq!(kind(None), Kind::Starting);
        assert_eq!(kind(Some(not_added())), Kind::NotAdded);
        assert_eq!(kind(Some(app())), Kind::Connected);
        assert_eq!(kind(Some(App { online: false, ..app() })), Kind::NotConnected);
        assert_eq!(kind(Some(App { online: false, refused: "removed".into(), ..app() })), Kind::Removed);
        let now = standing(Some(app()), None, false);
        assert_eq!((now.name.as_str(), now.server.as_str(), now.by_service), ("Den", "https://r.example", false));
        assert_eq!((now.access, now.files, now.after_restart), (true, Some(true), AfterRestart::SignedIn));
        assert!(now.can_have_service && now.far && now.service_version.is_empty());
        // The address of a computer that was removed from the app fills the field again.
        let gone = standing(Some(App { server: "https://r.example".into(), ..not_added() }), None, false);
        assert_eq!((gone.kind, gone.server.as_str(), gone.after_restart), (Kind::NotAdded, "https://r.example", AfterRestart::No));
    }

    #[test]
    fn a_computer_that_asks_shows_its_code_also_when_it_was_added_before() {
        let asking = Asking { server: "https://new.example".into(), code: "123 456".into(), confirm: false, request: String::new() };
        for before in [not_added(), App { online: false, refused: "removed".into(), ..app() }] {
            let now = standing(Some(App { asking: Some(asking.clone()), ..before }), None, false);
            assert_eq!((now.kind, now.server.as_str(), now.by_service), (Kind::Asking, "https://new.example", false));
        }
        let by_service = Status { asking: Some(asking), ..set_up() };
        let now = standing(Some(not_added()), service(Life::Runs, Some(by_service.clone())), false);
        assert_eq!((now.kind, now.by_service), (Kind::Asking, true));
        assert_eq!(now.asking.unwrap().code, "123 456");
        // It stopped meanwhile: nobody asks any more.
        let now = standing(Some(not_added()), service(Life::Stopped, Some(by_service)), false);
        assert_eq!((now.kind, now.asking), (Kind::NotAdded, None));
    }

    #[test]
    fn a_service_that_was_never_added_leaves_the_computer_to_the_app() {
        for life in [Life::Runs, Life::Away, Life::Stopped] {
            let now = standing(Some(app()), service(life, Some(set_up())), false);
            assert_eq!((now.kind, now.by_service, now.name.as_str()), (Kind::Connected, false, "Den"), "{life:?}");
            assert_eq!((now.after_restart, now.can_have_service), (AfterRestart::SignedIn, true), "it can take over still");
            assert_eq!(now.service_version, "0.11.0", "so that the window offers to finish the setup");
        }
        // Right after a restart it says nothing, and the app shares all the same.
        assert_eq!(standing(Some(app()), service(Life::Runs, Some(Status::default())), false).kind, Kind::Connected);
        assert_eq!(standing(Some(app()), service(Life::Away, None), false).kind, Kind::Connected);
        // Neither is added.
        let failed = Status { problem: "The request was rejected.".into(), ..set_up() };
        let now = standing(Some(not_added()), service(Life::Runs, Some(failed)), false);
        assert_eq!((now.kind, now.by_service, now.can_have_service), (Kind::NotAdded, false, true));
        assert_eq!(now.problem, "The request was rejected.");
    }

    #[test]
    fn a_helper_that_says_nothing_yet_is_not_taken_for_a_computer_that_is_not_added() {
        for mark in [true, false] {
            for status in [None, Some(Status::default())] {
                let now = standing(Some(not_added()), service(Life::Runs, status), mark);
                assert_eq!((now.kind, now.by_service), (Kind::Starting, true), "the note is there: {mark}");
            }
        }
        // The app has an entry of its own, and must not say that this one is how the computer stands.
        let now = standing(Some(app()), service(Life::Runs, Some(Status::default())), true);
        assert_eq!((now.kind, now.by_service, now.reached), (Kind::Starting, true, Some(true)));
        // Nobody knows yet whether the app is needed: its start entry stays as it is.
        assert_eq!(standing(Some(not_added()), service(Life::Runs, None), false).reached, None);
    }

    #[test]
    fn a_stopped_service_is_not_believed_when_its_file_says_online() {
        for mark in [true, false] {
            let now = standing(Some(app()), service(Life::Stopped, Some(Status { connected: vec!["Mona".into()], ..added() })), mark);
            assert_eq!((now.kind, now.by_service, now.online), (Kind::ServiceStopped, true, false));
            assert_eq!((now.after_restart, now.connected.len(), now.by_address), (AfterRestart::No, 0, false));
            assert_eq!(now.name, "Den PC");
        }
        // Linux after a restart: the file is gone too.
        assert_eq!(standing(Some(app()), service(Life::Stopped, None), true).kind, Kind::ServiceStopped);
        assert_eq!(standing(Some(not_added()), service(Life::Stopped, None), false).kind, Kind::ServiceStopped);
        assert_eq!(standing(Some(app()), service(Life::Away, Some(added())), true).kind, Kind::Starting);
    }

    #[test]
    fn the_service_that_shares_the_computer_is_what_is_shown_to_everybody() {
        // The person whose app handed it over, and a second one whose app was never added.
        for app in [Some(app()), Some(not_added()), None] {
            let now = standing(app, service(Life::Runs, Some(added())), false);
            assert_eq!((now.kind, now.by_service, now.online), (Kind::Connected, true, true));
            assert_eq!((now.name.as_str(), now.server.as_str()), ("Den PC", "https://s.example"));
            assert_eq!((now.after_restart, now.can_have_service, now.reached), (AfterRestart::Yes, false, Some(true)));
            assert!(!now.far, "the app itself is not what is used");
        }
        let mut off = service(Life::Runs, Some(added()));
        off.as_mut().unwrap().starts = false;
        assert_eq!(standing(None, off, false).after_restart, AfterRestart::No, "it does not start with the computer");
        let old = Status { files: None, ..added() };
        assert_eq!(standing(None, service(Life::Runs, Some(old)), false).files, None);
    }

    #[test]
    fn a_service_the_server_refuses_and_one_whose_server_is_away_are_told_apart() {
        let away = Status { online: false, ..added() };
        assert_eq!(standing(None, service(Life::Runs, Some(away.clone())), false).kind, Kind::NotConnected);
        let now = standing(None, service(Life::Runs, Some(Status { removed: "removed".into(), ..away })), false);
        assert_eq!((now.kind, now.by_service, now.after_restart), (Kind::Removed, true, AfterRestart::No));
    }

    #[test]
    fn a_screen_that_cannot_be_shared() {
        let dark = Status { online: false, no_screen: true, ..added() };
        let now = standing(Some(app()), service(Life::Runs, Some(dark)), true);
        assert_eq!((now.kind, now.name.as_str(), now.after_restart), (Kind::NoScreen, "Den PC", AfterRestart::Yes));
        // No helper has run since the computer started: whether it is added is not known, not "no".
        let unknown = Status { no_screen: true, ..Status::default() };
        assert_eq!(standing(Some(not_added()), service(Life::Runs, Some(unknown.clone())), false).kind, Kind::NoScreen);
        assert_eq!(standing(Some(not_added()), service(Life::Runs, Some(unknown.clone())), true).kind, Kind::NoScreen);
        // The app has the computer, and may be able to show this screen.
        assert_eq!(standing(Some(app()), service(Life::Runs, Some(unknown)), false).kind, Kind::Connected);
        let never = Status { no_screen: true, ..set_up() };
        assert_eq!(standing(Some(not_added()), service(Life::Runs, Some(never)), false).kind, Kind::NotAdded);
    }

    #[test]
    fn a_service_that_is_only_reached_by_its_address_can_be_added() {
        let direct = DirectStatus { enabled: true, listening: true, ..DirectStatus::default() };
        let now = standing(Some(not_added()), service(Life::Runs, Some(Status { direct: Some(direct), ..set_up() })), false);
        assert_eq!((now.kind, now.by_service, now.can_have_service, now.by_address), (Kind::NotAdded, true, true, true));
    }

    #[test]
    fn the_app_starts_with_the_computer_once_others_reach_it_either_way() {
        let reached = |app| standing(Some(app), None, false).reached;
        assert_eq!(reached(app()), Some(true));
        assert_eq!(reached(App { direct: Some(true), ..not_added() }), Some(true));
        assert_eq!(reached(not_added()), Some(false));
        // Until the core has said both, nothing is changed: an entry is not taken away and put
        // back at every start.
        assert_eq!(reached(App { direct: None, ..not_added() }), None);
        assert_eq!(standing(None, None, false).reached, None);
    }

    #[test]
    fn a_computer_used_with_nobody_there_is_one_either_way() {
        let far = |app| standing(Some(app), None, false).far;
        assert!(far(app()));
        assert!(far(App { direct: Some(true), ..not_added() }));
        assert!(!far(App { unattended: false, ..app() }));
    }

    #[test]
    fn why_there_can_be_no_service_is_said_only_where_the_app_shares() {
        let mut facts = Facts { app: Some(app()), shares: true, lacks: "wayland", ..Facts::default() };
        let now = stand(&facts);
        assert_eq!((now.can_have_service, now.no_service_why), (false, "wayland"));
        (facts.service, facts.shares) = (service(Life::Runs, Some(added())), false);
        assert_eq!(stand(&facts).no_service_why, "");
    }

    #[test]
    fn the_page_reads_these_names() {
        let now = standing(Some(app()), None, false);
        let text = serde_json::to_value(&now).unwrap();
        let mut names: Vec<_> = text.as_object().unwrap().keys().cloned().collect();
        names.sort();
        let expected = "access after_restart asking busy by_service can_have_service connected files kind name no_service_why online problem server service_version";
        assert_eq!(names.join(" "), expected);
        assert_eq!((text["kind"].as_str(), text["after_restart"].as_str()), (Some("connected"), Some("signed_in")));
        for (kind, word) in [
            (Kind::Starting, "starting"),
            (Kind::NotAdded, "not_added"),
            (Kind::Asking, "asking"),
            (Kind::NotConnected, "not_connected"),
            (Kind::Removed, "removed"),
            (Kind::ServiceStopped, "service_stopped"),
            (Kind::NoScreen, "no_screen"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), word);
        }
    }
}
