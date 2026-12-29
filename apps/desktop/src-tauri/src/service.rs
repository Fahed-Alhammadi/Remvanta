//! The system service: a PC that can be reached before anyone has signed in, and while it
//! is locked. Windows first (ADR 0016), then Linux with an X11 screen (ADR 0017). Design: docs/superpowers/specs/2026-12-21-system-service-design.md.
//!
//! The same program runs in three roles, picked by its first word:
//! - `service`: started by Windows itself, as the system, with no screen. It keeps one
//!   helper alive in the session that owns the screen and keyboard.
//! - `helper`: started by the service, as the system, inside that session. It is the host:
//!   it runs the core with the computer's own identity.
//! - `service-install`, `service-uninstall`, `service-join <server> [name]`, `service-leave`:
//!   run once by an administrator.
//!
//! This file holds what can be decided without Windows, so it is tested everywhere.

// Only Windows has the service; the decisions are still tested on every system.
#![cfg_attr(not(windows), allow(dead_code))]

use remvanta_engine::Command;
use std::path::{Path, PathBuf};

/// The version this program says it is (a test build may say another one).
pub const VERSION: &str = env!("REMVANTA_VERSION_SAID");

/// The role this start of the program has.
#[derive(Debug, PartialEq, Eq)]
pub enum Word {
    /// The app, as always.
    App,
    Service,
    Helper,
    /// A new version of the service that is being tried by the one that runs (`trial.rs`).
    /// It takes no argument: what root or the system runs is told nothing by a caller.
    Trial,
    Install,
    Uninstall,
    /// Adds the PC. `server` is its address: the PC then asks, and someone accepts it on the
    /// web page. The app hands its own PC over with a code behind the address (`#`), which
    /// needs no yes.
    Join {
        server: String,
        name: Option<String>,
    },
    /// An administrator turns "connect when nobody is here" on or off for the service.
    Unattended(bool),
    /// The same for files: whether sessions may pass them and look at the disk.
    Files(bool),
    /// An administrator lets the service forget its server. It names none.
    Leave,
    /// Direct connections of the service, which are gone: it only says so (`DIRECT_GONE`). An app from
    /// before 0.11 still asks for it.
    Direct,
    /// Windows: the app's firewall rule for direct connections. The uninstaller takes it back; none is made any more.
    Firewall(bool),
    /// What the installer runs, once, as an administrator: install, and add the PC when
    /// it was given a server.
    Setup {
        server: Option<String>,
        name: Option<String>,
    },
    /// A service word that cannot be followed: the text says why.
    Wrong(&'static str),
}

/// The answer to `service-direct`.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub const DIRECT_GONE: &str = "Direct connections were removed in version 0.11. Add this PC to your server in the Remvanta window.";

/// The first word of a service that is being tried, and what it adds to its helper's.
pub const TRIAL: &str = "service-trial";
pub const TRIAL_HELPER: &str = "--trial";

/// The folder of the service's trials, in the folder only administrators may open.
pub fn trial_folder(state: &Path) -> PathBuf {
    crate::trial::folder(&state.join("service"))
}

/// What the installed service asks of a new version: what its own helper does right now. The
/// trial must see a helper run (`screen`), also when this one's does not.
pub fn needs(helper: bool, screen: bool, status: Option<&Status>) -> crate::trial::Needs {
    crate::trial::Needs { online: helper && status.is_some_and(|status| status.online), screen }
}

/// Whether the installed service knows by now what its helper can do (`trial::settled`). At
/// the start of the PC there is no screen and no helper yet.
pub fn settled(helper: bool, status: Option<&Status>, waited: std::time::Duration) -> bool {
    let status = status.filter(|status| helper && !status.version.is_empty());
    crate::trial::settled(status.is_none_or(|status| status.enrolled), status.is_some_and(|status| status.online), waited)
}

/// How long a PC that had a screen to share waits for one before it takes a new version
/// without having seen its helper run.
#[cfg_attr(windows, allow(dead_code))] // Windows always has a screen in front
const SCREEN_LIFE: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 60 * 60);

/// Whether a new version has to wait for a screen: the helper is what makes the PC
/// reachable, and with none in front (a Wayland session, a text terminal) it would go in
/// without ever having run. A PC that has shown none for two weeks does not wait.
/// `last`: how long ago a helper ran here, if one ever did.
#[cfg_attr(windows, allow(dead_code))] // Windows always has a screen in front
pub fn waits_for_screen(screen: bool, last: Option<std::time::Duration>) -> bool {
    !screen && last.is_some_and(|last| last < SCREEN_LIFE)
}

/// The new version that waits for its trial, handed from the thread that looks for updates to
/// the service's loop. It counts as there until the loop is done with it: a look meanwhile
/// would unpack another version over the one that runs.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub struct Slot<T>(std::sync::Mutex<Held<T>>);

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
struct Held<T> {
    ready: Option<(T, std::time::Instant)>,
    tried: bool,
}

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
impl<T> Slot<T> {
    pub const fn new() -> Self {
        Slot(std::sync::Mutex::new(Held { ready: None, tried: false }))
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held<T>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn put(&self, ready: T) {
        self.held().ready = Some((ready, std::time::Instant::now()));
    }

    /// Whether a version waits or is being tried: then nobody looks for another.
    pub fn taken(&self) -> bool {
        let held = self.held();
        held.tried || held.ready.is_some()
    }

    /// Its wait begins anew.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn wait_again(&self) {
        if let Some((_, since)) = self.held().ready.as_mut() {
            *since = std::time::Instant::now();
        }
    }

    /// The version, when `due` says so of the time it has waited. `done` must follow.
    pub fn take(&self, due: impl FnOnce(std::time::Duration) -> bool) -> Option<T> {
        let mut held = self.held();
        let (ready, _) = held.ready.take_if(|(_, since)| due(since.elapsed()))?;
        held.tried = true;
        Some(ready)
    }

    /// The version that was taken is in place or its files are gone.
    pub fn done(&self) {
        self.held().tried = false;
    }
}

/// What a service that is being tried says about itself. Its helper is the host: without one
/// it runs only where there is no screen to share.
pub fn works(version: &str, helper: bool, screen: bool, status: Option<&Status>) -> crate::trial::Works {
    crate::trial::Works {
        version: version.into(),
        running: !screen || (helper && status.is_some()),
        online: needs(helper, screen, status).online,
        no_screen: !screen,
        unattended: status.is_some_and(|status| status.unattended),
        ..Default::default()
    }
}

/// Reads the role from the arguments (without the program's own name).
pub fn word(arguments: &[String]) -> Word {
    // `--ask` and `--server-key=` are options of adding the PC (see `asks` and `server_key`) and
    // `--talk=` how the app is spoken with (see `talk`): not among the words.
    let rest: Vec<String> = arguments
        .iter()
        .skip(1)
        .filter(|argument| *argument != "--ask" && *argument != NO_FILES && *argument != NO_WAIT)
        .filter(|argument| !argument.starts_with("--talk=") && !argument.starts_with(SERVER_KEY))
        .cloned()
        .collect();
    let rest = rest.as_slice();
    // A key that cannot be followed is never left out: it says which server is the right one.
    let keys: Vec<&str> = arguments.iter().filter_map(|argument| argument.strip_prefix(SERVER_KEY)).collect();
    if !keys.is_empty() && !(keys.len() == 1 && is_key(keys[0]) && rest.first().is_some_and(|server| hands_over(server))) {
        return Word::Wrong("--server-key= takes the key of the server, once, and only with an address that has a code.");
    }
    match arguments.first().map(String::as_str) {
        Some("service") => Word::Service,
        Some("helper") => Word::Helper,
        Some(TRIAL) => Word::Trial,
        Some("service-install") => Word::Install,
        Some("service-uninstall") => Word::Uninstall,
        Some("service-join") => match rest {
            [server] if names_a_server(server) => Word::Join { server: server.clone(), name: None },
            [server, name] if names_a_server(server) && !name.trim().is_empty() && !name.starts_with("--") => {
                Word::Join { server: server.clone(), name: Some(name.clone()) }
            }
            _ => Word::Wrong("usage: remvanta service-join <your server's address> [name]"),
        },
        Some("service-unattended") => match rest {
            [choice] if choice == "on" => Word::Unattended(true),
            [choice] if choice == "off" => Word::Unattended(false),
            _ => Word::Wrong("usage: remvanta service-unattended on|off"),
        },
        Some("service-files") => match rest {
            [choice] if choice == "on" => Word::Files(true),
            [choice] if choice == "off" => Word::Files(false),
            _ => Word::Wrong("usage: remvanta service-files on|off"),
        },
        Some("service-leave") => match rest {
            [] => Word::Leave,
            _ => Word::Wrong("usage: remvanta service-leave"),
        },
        Some("service-direct") => Word::Direct,
        Some("direct-firewall") => match rest {
            [choice] if choice == "open" => Word::Firewall(true),
            [choice] if choice == "close" => Word::Firewall(false),
            _ => Word::Wrong("usage: remvanta direct-firewall open|close"),
        },
        Some("service-setup") => match rest {
            [] => Word::Setup { server: None, name: None },
            [server] if server.trim().is_empty() => Word::Setup { server: None, name: None },
            [server] if names_a_server(server) => Word::Setup { server: Some(server.clone()), name: None },
            [server, name] if names_a_server(server) && !name.starts_with("--") => {
                Word::Setup { server: Some(server.clone()), name: Some(name.clone()).filter(|name| !name.trim().is_empty()) }
            }
            _ => Word::Wrong("usage: remvanta service-setup [<your server's address> [name]]"),
        },
        _ => Word::App,
    }
}

/// An option of the app and the installer: the step is done once the PC has asked. The app's
/// window shows the code and that it waits.
pub const NO_WAIT: &str = "--no-wait";

/// Said where nobody can be asked for the last word on a server without https.
pub const NO_HTTPS: &str = "Without https this PC is added by an administrator in a terminal, who compares the code: remvanta service-join and the server's address.";

/// Whether a server can be asked with these options, looked at before anything is changed: a
/// service that was set up for nothing would only be in the way. `wait`: whoever runs the command
/// waits for the answer, and can be asked for the last word.
pub fn can_be_asked(server: &str, wait: bool) -> Result<(), String> {
    let plain = !hands_over(server) && server.trim_start().to_ascii_lowercase().starts_with("http://");
    if plain && !wait { Err(NO_HTTPS.into()) } else { Ok(()) }
}

/// The PC is added with files turned off, as the app that hands it over had them.
pub const NO_FILES: &str = "--no-files";

/// The signing key the server must show: the one the app that hands its PC over knows. Over plain http
/// nothing else says that it is the same server.
const SERVER_KEY: &str = "--server-key=";

/// The key on an administrator's command line, or empty.
pub fn server_key(arguments: &[String]) -> &str {
    arguments.iter().find_map(|argument| argument.strip_prefix(SERVER_KEY)).unwrap_or_default()
}

fn is_key(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '-' | '_' | '='))
}

/// Whether an address has a code behind it: with one an app hands its own PC over.
pub fn hands_over(server: &str) -> bool {
    server.contains('#')
}

/// Whether an identity that a removed service left here has to go before the service is set up for `server`.
/// The identity stays when a service is removed, so that it can come back as the same PC. But set up for
/// another server, or in the place of the app's own entry, it would be refused because the PC is "already added",
/// and the app would stop sharing the PC for a service that is somewhere else.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub fn left_behind(identity: &str, server: &str) -> bool {
    let identity: serde_json::Value = serde_json::from_str(identity).unwrap_or_default();
    let plain = |address: &str| address.trim().trim_end_matches('/').to_ascii_lowercase();
    // A bare name means https, as for the core.
    let same = |address: &str| {
        let kept = plain(identity["server"].as_str().unwrap_or_default());
        kept == plain(address) || kept == format!("https://{}", plain(address))
    };
    identity["device_id"].is_string() && (hands_over(server) || !same(server))
}

/// Whether a word can be a server's address, so that a mistyped option is not taken for one.
/// The core checks the address itself.
fn names_a_server(text: &str) -> bool {
    !text.is_empty() && !text.starts_with('-') && !text.contains(char::is_whitespace)
}

/// How Windows knows the service. A development build is a service of its own.
pub fn service_name(dev: bool) -> &'static str {
    if dev { "RemvantaDevService" } else { "RemvantaService" }
}

pub fn display_name(dev: bool) -> &'static str {
    if dev { "Remvanta Dev Service" } else { "Remvanta Service" }
}

/// The computer's own identity: under the folder all users share (`C:\ProgramData`), never
/// in one person's folder. Only administrators and the system may open it.
pub fn machine_state_dir(program_data: &Path, dev: bool) -> PathBuf {
    program_data.join(crate::paths::app_name(dev))
}

/// Where the service's copy of the program lives: under `C:\Program Files`, which a person
/// without administrator rights cannot write. The app's own folder is writable by its
/// user, and a program the system runs must never come from there.
pub fn service_exe(program_files: &Path, dev: bool) -> PathBuf {
    program_files.join(if dev { "Remvanta Dev Service" } else { "Remvanta Service" }).join("remvanta.exe")
}

/// The command line of a role, with the program's path in quotes.
pub fn command_line(exe: &Path, word: &str) -> String {
    format!("\"{}\" {word}", exe.display())
}

/// Windows' number for "no session owns the screen right now".
pub const NO_SESSION: u32 = 0xFFFF_FFFF;

/// What the service does about its helper.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// The right helper runs, or there is no screen to serve.
    Nothing,
    /// Start one in this session.
    Start(u32),
    /// The helper serves a session that no longer owns the screen: stop it.
    Stop,
}

/// Decides from the session that owns the screen and the session of the helper that runs,
/// if one does. Called again after every step, so one thing at a time is enough.
pub fn step(console: u32, helper: Option<u32>) -> Step {
    match helper {
        Some(session) if session == console => Step::Nothing,
        Some(_) => Step::Stop,
        None if console == NO_SESSION => Step::Nothing,
        None => Step::Start(console),
    }
}

/// How long the service waits before it starts a helper again, after `failures` helpers in
/// a row ended within seconds. A helper that cannot run must not spin the computer.
pub fn wait_before_start(failures: u32) -> std::time::Duration {
    std::time::Duration::from_secs(match failures {
        0 => 0,
        1 => 2,
        2 => 10,
        _ => 60,
    })
}

/// Windows lets a program send Ctrl+Alt+Delete only when a setting allows it
/// (`SoftwareSASGeneration`: 1 services, 2 ease of access apps, 3 both). Gives the value to
/// write so that services may, or None when the setting already allows them. What was
/// allowed before stays allowed.
pub fn sas_policy(existing: Option<u32>) -> Option<u32> {
    match existing.unwrap_or(0) {
        1 | 3 => None,
        2 => Some(3),
        _ => Some(1),
    }
}

/// What the banner says while someone is connected: on every screen Windows shows, the
/// sign-in screen included, so a person who walks up to the PC sees it. `names` are the
/// computers connected now. None when nobody is. A far computer chooses its own name, so what
/// is always the same stands first: a long name is cut at its end and pushes nothing away.
pub fn banner_text(names: &[String]) -> Option<String> {
    let who: Vec<String> = names.iter().map(|name| shown(name)).collect();
    let who: String = who.join(", ").chars().take(60).collect();
    Some(match names.len() {
        0 => return None,
        1 => format!("Connected with Remvanta, click here to end it: {who}"),
        count => format!("{count} connections with Remvanta, click here to end them: {who}"),
    })
}

/// For how long the banner was wanted and stood nowhere, over all sessions. A program of the signed-in person can make a
/// desktop that is closed to the system and switch to it: no banner can stand there. The sessions are ended then, and no
/// new one goes on until a banner could stand again.
#[derive(Default)]
pub struct Unseen(std::time::Duration);

impl Unseen {
    /// Longer than Windows takes to change to another desktop, such as its lock screen.
    const AT_MOST: std::time::Duration = std::time::Duration::from_secs(3);

    /// One look, `passed` after the one before. `seen`: the banner's window stands on the desktop that is on screen, also
    /// when nobody is connected and it is not shown. True for as long as no session may go on. A window that stands pays
    /// only a quarter of its time back: neither a new session nor a moment with the banner gives a program all the time again.
    pub fn too_long(&mut self, wanted: bool, seen: bool, passed: std::time::Duration) -> bool {
        self.0 = match (wanted, seen) {
            (_, true) => self.0.saturating_sub(passed / 4),
            (true, false) => (self.0 + passed).min(Self::AT_MOST),
            (false, false) => self.0,
        };
        self.0 >= Self::AT_MOST
    }

    /// Whether it has to be tried if the banner's window can stand, though nobody is connected.
    pub fn owes(&self) -> bool {
        !self.0.is_zero()
    }
}

/// How often the service looks for a newer version of itself: often enough that it follows soon when a person
/// updates the app. The app does not tell it, so nobody can order it to. A look is one small file.
pub const UPDATE_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// The wait after a version was offered and could not be made ready: that look was a whole download.
pub const UPDATE_AGAIN: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// The service's looks for updates.
#[derive(Default)]
pub struct Looks {
    last: Option<std::time::Instant>,
    /// The last one downloaded a version, or tried to, and failed.
    heavy: bool,
    /// What went wrong last, so that hours without a network do not fill the log.
    error: String,
}

impl Looks {
    /// Whether the service looks now. Never while someone is connected: putting a new version in place restarts the
    /// helper and would cut them off.
    pub fn now(&self, busy: bool) -> bool {
        // Test hook: a development build can be told not to wait so long.
        if !busy
            && !self.heavy
            && crate::hooks::trial("every")
                .and_then(|seconds| seconds.parse().ok())
                .is_some_and(|every: u64| self.last.is_some_and(|at| at.elapsed().as_secs() >= every))
        {
            return true;
        }
        update_now(busy, self.last.map(|at| at.elapsed()), self.heavy)
    }

    /// One look. `fetch` says through its argument that it takes the version that is offered, before it downloads it.
    pub fn look<T>(&mut self, fetch: impl FnOnce(&std::cell::Cell<bool>) -> Result<Option<T>, String>) -> Option<T> {
        self.last = Some(std::time::Instant::now());
        let took = std::cell::Cell::new(false);
        let result = fetch(&took);
        // From the end of a long download, not from its start.
        self.last = Some(std::time::Instant::now());
        self.heavy = took.get() && result.is_err();
        match result {
            Ok(ready) => {
                self.error.clear();
                ready
            }
            Err(error) => {
                if error != self.error {
                    remvanta_engine::note(&format!("service: the update was not installed: {error}"));
                    self.error = error;
                }
                None
            }
        }
    }
}

fn update_now(busy: bool, since_last_look: Option<std::time::Duration>, heavy: bool) -> bool {
    !busy && since_last_look.is_none_or(|since| since >= if heavy { UPDATE_AGAIN } else { UPDATE_EVERY })
}

/// How the service runs the signed installer it downloaded: silently, and only to take the
/// program out of it into `folder`. Nothing is installed for the system's own account.
pub fn extract_arguments(folder: &Path) -> Vec<String> {
    vec!["/S".into(), "/ONLYPROGRAM".into(), format!("/D={}", folder.display())]
}

/// Whether an offered version is put in place. One that was put in place before is not
/// taken again: if it did not take, doing it again every time the service starts would
/// keep the PC restarting its helper for nothing.
pub fn worth_taking(offered: &str, taken_before: Option<&str>) -> bool {
    taken_before.map(str::trim) != Some(offered.trim())
}

/// Whether the system service is set up on this computer. Windows and Linux have one.
pub fn installed() -> bool {
    #[cfg(windows)]
    {
        let key = format!(r"SYSTEM\CurrentControlSet\Services\{}", service_name(crate::paths::DEV));
        windows_registry::LOCAL_MACHINE.open(key).is_ok()
    }
    #[cfg(target_os = "linux")]
    {
        linux::installed()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    false
}

/// The service as everybody on this computer may see it.
pub struct Seen {
    pub runs: bool,
    /// It starts with the computer.
    pub starts: bool,
    /// Its last word. It stays when the service stops.
    pub status: Option<Status>,
}

/// None where no service is set up.
pub fn seen() -> Option<Seen> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        installed().then(|| {
            let (runs, starts) = system::alive();
            // Read once more when it is not there: its helper may be putting a new one in its place.
            let status = system::read_status().or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(100));
                system::read_status()
            });
            Seen { runs, starts, status }
        })
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// Why this computer cannot have the service, or empty: `mac`, `wayland`, `no_systemd` or `no_pkexec`.
pub fn lacks() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        linux::lacks()
    }
    #[cfg(not(target_os = "linux"))]
    if cfg!(windows) { "" } else { "mac" }
}

/// Whether the service's program that is in place stays there: it updates itself, and the app that
/// sets it up may be older. `there`: what its file says.
pub fn keeps_program(there: Option<&str>, own: &str) -> bool {
    there.is_some_and(|there| crate::trial::at_least(there, own) && !crate::trial::at_least(own, there))
}

/// The first service that can ask a server, and ask again after it was removed there.
const FIRST_THAT_ASKS: &str = "0.11.0";

/// Whether a service of this version takes an address without a code. One of this program's own
/// version does, also while that still carries the number of the last release.
pub fn knows_asking(version: &str, own: &str) -> bool {
    version == own || crate::trial::at_least(version, FIRST_THAT_ASKS)
}

/// Whether the service's own program repairs it. Only an administrator can change that one, so it goes before
/// this app's. `there`: the version its file says, if there is one. One of this program's own version counts, as in `knows_asking`.
pub fn repairs_itself(there: Option<&str>, own: &str) -> bool {
    let at_least = crate::trial::at_least;
    there.is_some_and(|there| at_least(there, FIRST_THAT_ASKS) || (at_least(there, own) && at_least(own, there)))
}

/// Lets an administrator start the service again, or set it up again where it is gone.
pub fn repair() -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    let there = system::installed_version();
    #[cfg(not(any(windows, target_os = "linux")))]
    let there: Option<String> = None;
    administer(repairs_itself(there.as_deref(), VERSION), "service-setup")
}

/// Whether the service can be told now to forget its server. An older program takes the word for a start of
/// the app, and would open that as an administrator.
pub fn can_leave(seen: Option<&Seen>, own: &str) -> Result<(), &'static str> {
    let seen = seen.ok_or("There is no Remvanta service on this computer.")?;
    let version = seen.status.as_ref().map(|status| status.version.as_str()).unwrap_or_default();
    match version {
        _ if !seen.runs => Err("The Remvanta service does not run. Repair it first."),
        "" => Err("The Remvanta service has not said yet how it stands. Try again in a moment."),
        _ if !knows_asking(version, own) => Err("The service on this PC cannot do this yet. It updates itself."),
        _ => Ok(()),
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
const NO_SERVICE: &str = "This computer has no Remvanta service.";

/// Lets an administrator run one of the service's commands, and says what came of it. `there`: with the
/// service's own program, else with this one.
pub fn administer(there: bool, words: &str) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        system::converse(there, words)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (there, words);
        Err(NO_SERVICE.into())
    }
}

/// The same for a service from before 0.8, which does not say what came of it.
pub fn administer_unheard(words: &str) -> Result<(), String> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        system::elevate(words)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = words;
        Err(NO_SERVICE.into())
    }
}

/// Puts a program in the place of the service's. All that can fail by itself is done in `prepare`, while
/// the service that is there still serves. It may have updated itself meanwhile: once it is stopped, `newer`
/// says so, and it is only started (`start`). After an error it is brought `back`. True: its own program stays.
pub fn exchange_program<T>(
    prepare: impl FnOnce() -> Result<T, String>,
    stop: impl FnOnce(),
    newer: impl FnOnce() -> bool,
    start: impl FnOnce() -> Result<(), String>,
    put: impl FnOnce(T) -> Result<(), String>,
    back: impl FnOnce(),
) -> Result<bool, String> {
    let ready = prepare()?;
    stop();
    let stays = newer();
    let done = if stays { start() } else { put(ready) };
    done.inspect_err(|_| back())?;
    Ok(stays)
}

/// An `old` that is left from an earlier update must be gone before a program is moved there: the way back
/// would take it for the one that was just moved away.
pub fn old_is_gone(old: &Path) -> Result<(), String> {
    if old.exists() {
        return Err(format!(
            "{} is left from an earlier update and could not be removed. Restart this computer and try again.",
            old.display()
        ));
    }
    Ok(())
}

/// Puts back what this run moved from `program` to `old`. What stands there now goes `aside`, and comes back
/// when the old one cannot: a newer program is better than none. `moved`: whether anything was moved.
pub fn bring_back(moved: bool, program: &Path, old: &Path, aside: &Path, rename: impl Fn(&Path, &Path) -> std::io::Result<()>) {
    if !moved || !old.exists() {
        return;
    }
    if program.exists() {
        let _ = rename(program, aside);
    }
    if rename(old, program).is_err() && !program.exists() {
        let _ = rename(aside, program);
    }
}

/// Where a file sent to this PC through the service is put. The service is nobody's own
/// account, so it has no Downloads folder of a person: the one every user of the PC shares.
pub fn received_files_dir(public: &Path) -> PathBuf {
    public.join("Downloads")
}

/// Whether a request that needs a yes is put to the person at the PC. Only on a signed-in
/// person's own desktop ("Default"): at the lock screen or the sign-in screen whoever stands
/// there is not known to be allowed to say yes.
pub fn may_ask(desktop_on_screen: &str) -> bool {
    desktop_on_screen.eq_ignore_ascii_case("Default")
}

/// A name from the network, made fit to show: one line, not too long, never empty.
fn shown(name: &str) -> String {
    // Not drawn, but they change how the sentence reads; a quote would end the name early.
    let hidden =
        |c: char| matches!(c, '"' | '\u{61C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    let clean: String = name.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let clean = clean.trim();
    if clean.is_empty() { "Someone".into() } else { clean.chars().take(60).collect() }
}

/// The question the person at the PC is asked, in a plain Windows message with Yes and No.
pub fn question_text(user: &str, controller: &str, capabilities: &[String]) -> String {
    let wishes: Vec<&str> = capabilities.iter().filter_map(|capability| wish(capability)).collect();
    format!(
        "{} asks to connect to this PC from \"{}\" with Remvanta.\n\nThey ask to: {}.\n\nAllow it?",
        shown(user),
        shown(controller),
        wishes.join(", ")
    )
}

/// What the app on this PC may read about the service, to show it: no secret is in it. An older app may read
/// it too, so the fields without a default always stay: with one of them missing it could read nothing.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub struct Status {
    pub version: String,
    pub enrolled: bool,
    /// Which computer it is for its server. A service that is added again is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<remvanta_engine::Uuid>,
    pub name: String,
    pub server: String,
    pub organization: String,
    pub online: bool,
    pub unattended: bool,
    /// Whether sessions may pass files. None: said by a version that has no such switch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<bool>,
    pub verification_code: String,
    pub key_protection: String,
    /// The people connected now.
    pub connected: Vec<String>,
    /// Linux: what the screen shows now cannot be shared (a Wayland session, or a text
    /// terminal), so nobody can connect until that changes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_screen: bool,
    /// Set while the PC asks a server to add it: the app shows the code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<remvanta_engine::Asking>,
    /// Why the PC was not added the last time an administrator tried.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub problem: String,
    /// It left its server, but could not tell it: the entry there is still to be removed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub not_told: bool,
    /// Why its server does not accept it any more: `removed`, `unknown`, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub removed: String,
    /// A newer version that was tried on this PC and did not work.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub refused: String,
}

/// True when an administrator's command carries `--ask`: the PC is added with "connect
/// when nobody is here" off.
pub fn asks(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| argument == "--ask")
}

/// Whether the service has taken over the PC this app had added: it is on the app's own server
/// now, as another computer than it was before, if it was one. A service from before 0.11 does not
/// say which computer it is; where that one was added already, nothing is taken for a success.
pub fn taken_over(before: Option<&Status>, now: Option<&Status>, server: &str) -> bool {
    let same = |a: &str, b: &str| a.trim_end_matches('/').eq_ignore_ascii_case(b.trim_end_matches('/'));
    let anew = |now: &Status| match before.filter(|before| before.enrolled) {
        None => true,
        Some(before) => before.device_id.is_some() && now.device_id.is_some() && now.device_id != before.device_id,
    };
    now.is_some_and(|now| now.enrolled && same(&now.server, server) && anew(now))
}

/// What the app tells its core once the service has taken the PC over: stop sharing it.
/// The app stays added: its entry is the way back when the service's is removed.
pub fn stand_back() -> [Command; 2] {
    [Command::SetUnattended { enabled: false }, Command::SetHosting { enabled: false }]
}

/// What a yes to the question allows: only what the question named.
pub fn asked_capabilities(capabilities: &[String]) -> Vec<String> {
    capabilities.iter().filter(|capability| wish(capability).is_some()).cloned().collect()
}

/// How the question names one thing that is asked for. What it cannot name is not asked.
fn wish(capability: &str) -> Option<&'static str> {
    match capability {
        "view" => Some("see the screen"),
        "control" => Some("use the mouse and keyboard"),
        "clipboard" => Some("pass clipboard text"),
        "files" => Some("send files to this PC"),
        "browse" => Some("open and copy your files"),
        "audio" => Some("hear this PC's sound"),
        _ => None,
    }
}

/// What the app starts as an administrator to let the service take the PC over: the
/// setup step with the line the server gave, and the key this app knows that server by. None for a line
/// that is not one word, which could smuggle another option in, and for a server without https whose key
/// is not known.
pub fn take_over_arguments(line: &str, key: &str, unattended: bool, files: bool) -> Option<String> {
    let (address, code) = line.split_once('#')?;
    let plain = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_graphic() && c != '"' && c != '#');
    let web = address.starts_with("https://") || address.starts_with("http://");
    let key = match key {
        "" if address.starts_with("https://") => String::new(),
        key if is_key(key) => format!(" {SERVER_KEY}{key}"),
        _ => return None,
    };
    (web && plain(address) && plain(code))
        .then(|| format!("service-setup {line}{key}{}{}", if unattended { "" } else { " --ask" }, if files { "" } else { " --no-files" }))
}

/// What the app starts as an administrator to set the service up and let it ask this server to add
/// the PC. None for an address that is not one plain word with https.
pub fn ask_arguments(address: &str, unattended: bool, files: bool) -> Option<String> {
    asking("service-setup", address, unattended, files)
}

/// The same for a service that is there and runs: only the asking.
pub fn ask_again_arguments(address: &str, unattended: bool, files: bool) -> Option<String> {
    asking("service-join", address, unattended, files)
}

/// The address becomes part of an administrator's command line, on Windows as one text. A `#`
/// would make it a line with a code, with which nobody is asked.
fn asking(word: &str, address: &str, unattended: bool, files: bool) -> Option<String> {
    let host = address.strip_prefix("https://")?;
    let plain = |c: char| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '`' | '#' | '\\' | '<' | '>' | '|');
    (host.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '[') && host.chars().all(plain))
        .then(|| format!("{word} {address} {NO_WAIT}{}{}", if unattended { "" } else { " --ask" }, if files { "" } else { " --no-files" }))
}

/// How the PC names its system to the server when the service hosts it. The console shows
/// it, and offers Ctrl+Alt+Del in "Send keys" for a Windows computer whose system ends so
/// (`apps/console/src/viewer/input.ts` has the same words).
pub fn system_name(system: &str) -> String {
    const MARK: &str = " (service)";
    let room = 64 - MARK.len();
    format!("{}{MARK}", system.chars().take(room).collect::<String>())
}

/// Who may open the computer's own folder, written the way Windows takes it when the folder
/// is made: owned by the administrators, nothing inherited from the folder above, everything
/// for the system (SY) and the administrators (BA), and nobody else.
pub const STATE_FOLDER_SECURITY: &str = "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// Whether a folder that was already there may be trusted with the computer's identity:
/// only when the system or the administrators own it. Every user may make folders in
/// ProgramData, and an owner can always let themselves back in.
pub fn owner_trusted(owner: &str) -> bool {
    // The same on every Windows: the system, and the administrators group.
    matches!(owner, "S-1-5-18" | "S-1-5-32-544")
}

/// The first version whose program can be the service. An older one put in the service's
/// place would leave the PC unreachable.
pub const FIRST_WITH_SERVICE: &str = "0.5.0";

/// Whether the program taken out of a downloaded installer may replace the service: it must
/// be the version the feed offered (`inside` is what the file itself says), newer than the
/// one running, and able to be the service. The signature covers the file, not the number
/// the feed gives it.
pub fn swap_allowed(offered: &str, inside: Option<&str>, running: &str) -> Result<(), String> {
    // The first three numbers: a file says "0.5.1.0" where the feed says "0.5.1".
    fn numbers(text: &str) -> Option<[u64; 3]> {
        let mut parts = text.trim().split('.').map(|part| part.parse::<u64>().ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    }
    let offered_as = numbers(offered).ok_or_else(|| format!("the offered version {offered} is not a version"))?;
    let inside_text = inside.ok_or("the downloaded program does not say its version")?;
    let inside_as = numbers(inside_text).ok_or_else(|| format!("the downloaded program's version {inside_text} is not a version"))?;
    if inside_as != offered_as {
        return Err(format!("the feed offered {offered} but the program inside is {inside_text}"));
    }
    if numbers(running).is_some_and(|running| inside_as <= running) {
        return Err(format!("{inside_text} is not newer than {running}"));
    }
    if numbers(FIRST_WITH_SERVICE).is_some_and(|first| inside_as < first) {
        return Err(format!("{inside_text} cannot be the service"));
    }
    Ok(())
}

/// What the helper answers when someone asks to connect and a person would have to say
/// yes. Until the app in a person's session can show that question for the service, there
/// is nobody to ask: the request is refused. Sessions with nobody asked never come here.
pub const ANSWER_WHEN_ASKED: bool = false;

#[cfg(windows)]
mod banner;
#[cfg(windows)]
pub mod win;
/// The service of the system this program was built for.
#[cfg(target_os = "linux")]
pub use linux as system;
#[cfg(windows)]
pub use win as system;
#[cfg(any(windows, target_os = "linux"))]
mod host;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod seat;
pub mod talk;
#[cfg(target_os = "linux")]
mod x11;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testfolder::TestFolder;

    fn arguments(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn the_first_word_picks_the_role_and_anything_else_is_the_app() {
        assert_eq!(word(&arguments(&[])), Word::App);
        assert_eq!(word(&arguments(&["--background"])), Word::App);
        assert_eq!(word(&arguments(&["service"])), Word::Service);
        assert_eq!(word(&arguments(&["helper"])), Word::Helper);
        assert_eq!(word(&arguments(&["service-install"])), Word::Install);
        assert_eq!(word(&arguments(&["service-uninstall"])), Word::Uninstall);
        // A role is only its first word: the app is never turned into a service by an option.
        assert_eq!(word(&arguments(&["--background", "service"])), Word::App);
    }

    #[test]
    fn a_service_that_is_tried_is_told_nothing_and_says_what_its_helper_does() {
        assert_eq!(word(&arguments(&["service-trial"])), Word::Trial);
        assert_eq!(word(&arguments(&["service-trial", "/tmp/other"])), Word::Trial, "and what follows is not read");
        assert_eq!(word(&arguments(&["helper", TRIAL_HELPER])), Word::Helper);
        let status = Status { online: true, ..Default::default() };
        assert!(needs(true, true, Some(&status)).online);
        assert!(!needs(false, true, Some(&status)).online, "a helper that is gone left its last word behind");
        assert!(!works("0.8.0", true, true, None).running, "its helper has said nothing yet");
        assert!(works("0.8.0", true, true, Some(&status)).online);
        assert!(!works("0.8.0", false, true, Some(&status)).running);
        assert!(!waits_for_screen(true, None) && !waits_for_screen(false, None), "a PC that never had one");
        assert!(waits_for_screen(false, Some(std::time::Duration::from_secs(60))));
        assert!(!waits_for_screen(false, Some(SCREEN_LIFE)));
        let known = Status { version: "0.7.4".into(), enrolled: true, ..Default::default() };
        let at_once = std::time::Duration::ZERO;
        assert!(!settled(false, None, at_once), "the PC has just started");
        assert!(!settled(true, Some(&known), at_once), "it is still connecting");
        assert!(settled(true, Some(&Status { online: true, ..known.clone() }), at_once));
        assert!(settled(true, Some(&Status { enrolled: false, ..known }), at_once), "on no server");
        assert!(!works("0.8.0", false, true, Some(&status)).online, "nor is it connected without its helper");
        let nothing = works("0.8.0", false, false, None);
        assert!(nothing.running && nothing.no_screen);
    }

    #[test]
    fn nobody_looks_for_another_version_while_one_waits_or_is_tried() {
        let slot = Slot::new();
        assert!(!slot.taken());
        slot.put("0.8.1");
        assert!(slot.taken());
        assert_eq!(slot.take(|_| false), None);
        assert_eq!(slot.take(|_| true), Some("0.8.1"));
        assert!(slot.taken(), "it is being tried");
        slot.done();
        assert!(!slot.taken());
    }

    #[test]
    fn joining_needs_a_servers_address() {
        assert_eq!(
            word(&arguments(&["service-join", "https://r.example#ABCD-EFGH"])),
            Word::Join { server: "https://r.example#ABCD-EFGH".into(), name: None }
        );
        assert_eq!(
            word(&arguments(&["service-join", "https://r.example#ABCD-EFGH", "Front desk"])),
            Word::Join { server: "https://r.example#ABCD-EFGH".into(), name: Some("Front desk".into()) }
        );
        assert!(matches!(word(&arguments(&["service-join"])), Word::Wrong(_)));
        assert_eq!(word(&arguments(&["service-join", "https://r.example"])), Word::Join { server: "https://r.example".into(), name: None });
        assert_eq!(word(&arguments(&["service-join", "r.example", "--no-wait"])), Word::Join { server: "r.example".into(), name: None });
        assert_eq!(
            word(&arguments(&["service-setup", "r.example", "--ask"])),
            Word::Setup { server: Some("r.example".into()), name: None }
        );
        assert!(matches!(word(&arguments(&["service-join", "r.example", "  "])), Word::Wrong(_)), "an empty name");
        assert!(matches!(word(&arguments(&["service-join", "r.example", "c", "d"])), Word::Wrong(_)));
        for wrong in ["--nowait", "a b.c", ""] {
            assert!(matches!(word(&arguments(&["service-join", wrong])), Word::Wrong(_)), "{wrong:?}");
        }
    }

    #[test]
    fn a_development_build_is_a_service_of_its_own_with_its_own_folders() {
        assert_ne!(service_name(true), service_name(false));
        assert_ne!(display_name(true), display_name(false));
        let data = Path::new("C:/ProgramData");
        assert_eq!(machine_state_dir(data, false), Path::new("C:/ProgramData/Remvanta"));
        assert_ne!(machine_state_dir(data, true), machine_state_dir(data, false));
        let files = Path::new("C:/Program Files");
        assert_eq!(service_exe(files, false), Path::new("C:/Program Files/Remvanta Service/remvanta.exe"));
        assert_ne!(service_exe(files, true), service_exe(files, false));
    }

    #[test]
    fn a_path_with_spaces_is_one_word_on_the_command_line() {
        assert_eq!(
            command_line(Path::new("C:/Program Files/Remvanta Service/remvanta.exe"), "helper"),
            "\"C:/Program Files/Remvanta Service/remvanta.exe\" helper"
        );
    }

    #[test]
    fn one_helper_runs_in_the_session_that_owns_the_screen() {
        assert_eq!(step(1, None), Step::Start(1), "nobody serves the screen yet");
        assert_eq!(step(1, Some(1)), Step::Nothing);
        assert_eq!(step(2, Some(1)), Step::Stop, "another person's session took the screen");
        assert_eq!(step(2, None), Step::Start(2), "and then the new session gets its helper");
        assert_eq!(step(NO_SESSION, None), Step::Nothing, "no screen at all, while sessions change");
        assert_eq!(step(NO_SESSION, Some(1)), Step::Stop);
    }

    #[test]
    fn a_helper_that_keeps_ending_is_started_ever_more_slowly() {
        assert_eq!(wait_before_start(0).as_secs(), 0);
        assert!(wait_before_start(1) < wait_before_start(2));
        assert!(wait_before_start(2) < wait_before_start(3));
        assert_eq!(wait_before_start(3), wait_before_start(50), "and never slower than a minute");
        assert_eq!(wait_before_start(50).as_secs(), 60);
    }

    #[test]
    fn ctrl_alt_delete_is_allowed_for_services_and_nothing_is_taken_away() {
        assert_eq!(sas_policy(None), Some(1));
        assert_eq!(sas_policy(Some(0)), Some(1));
        assert_eq!(sas_policy(Some(2)), Some(3), "ease of access apps keep their right");
        assert_eq!(sas_policy(Some(1)), None);
        assert_eq!(sas_policy(Some(3)), None);
    }

    #[test]
    fn the_banner_says_first_how_to_end_it_and_then_who_is_connected() {
        assert_eq!(banner_text(&[]), None);
        assert_eq!(banner_text(&["Fahed's Mac".into()]).as_deref(), Some("Connected with Remvanta, click here to end it: Fahed's Mac"));
        assert_eq!(
            banner_text(&["Fahed's Mac".into(), "Office PC".into()]).as_deref(),
            Some("2 connections with Remvanta, click here to end them: Fahed's Mac, Office PC")
        );
        assert_eq!(banner_text(&["  ".into()]).as_deref(), Some("Connected with Remvanta, click here to end it: Someone"));
    }

    #[test]
    fn a_name_cannot_change_what_the_banner_says() {
        const ONE: &str = "Connected with Remvanta, click here to end it: ";
        let after = |name: &str| banner_text(&[name.into()]).expect("text").strip_prefix(ONE).expect("the same words first").to_owned();
        assert_eq!(after(&"W".repeat(500)), "W".repeat(60));
        assert_eq!(after("a\nb\tc"), "a b c");
        // Marks that turn the direction of writing around, and signs that are not drawn.
        assert_eq!(after("\u{202E}CP\u{061C} \u{2066}siht\u{2069}\u{200F}\u{FEFF}"), "CP siht");
        assert_eq!(after("\u{202E}\u{200B}"), "Someone");
        let many = banner_text(&["W".repeat(500), "\u{202E}x".into(), "y".into()]).expect("text");
        assert_eq!(many, format!("3 connections with Remvanta, click here to end them: {}", "W".repeat(60)));
    }

    #[test]
    fn a_banner_that_stands_nowhere_is_noticed_and_a_change_of_desktop_is_not() {
        let look = std::time::Duration::from_millis(50);
        // How many of these looks it takes: `hidden` without the banner, then `shown` with it, again and again.
        let takes = |hidden: usize, shown: usize| {
            let mut unseen = Unseen::default();
            (0..100_000).find(|n| unseen.too_long(true, n % (hidden + shown) >= hidden, look)).map(|n| n + 1)
        };
        assert_eq!(takes(1, 0), Some(60), "3 s");
        assert!(takes(58, 2).is_some_and(|looks| looks <= 70), "up for a moment just before the time is over");
        assert_eq!(takes(6, 40), None, "a new desktop every 2 s, each with 0.3 s until the banner is there");
    }

    #[test]
    fn a_new_session_gets_no_new_time_without_a_banner() {
        let look = std::time::Duration::from_millis(50);
        let mut unseen = Unseen::default();
        assert!(!unseen.owes(), "a PC on which nothing was hidden tries nothing");
        assert!(!(0..40).any(|_| unseen.too_long(true, false, look)));
        assert!(!(0..1000).any(|_| unseen.too_long(false, false, look)), "nobody is connected: that is no time without a banner");
        assert!(unseen.owes());
        assert_eq!((0..100).find(|_| unseen.too_long(true, false, look)), Some(19), "the next session has only the second that is left");
        assert!((0..1000).all(|_| unseen.too_long(false, false, look)), "and after that no session is let in");
        assert!(unseen.too_long(true, false, look));
        // The desktop is an ordinary one again, whether somebody is connected or not.
        for wanted in [false, true] {
            assert!(!unseen.too_long(wanted, true, look), "sessions are let in at once");
            assert!((0..2).any(|_| unseen.too_long(true, false, look)), "with no new time");
        }
        // After a while it has all its time again, and nothing is tried any more.
        assert!(!(0..240).any(|_| unseen.too_long(false, true, look)));
        assert!(!unseen.owes());
        assert_eq!((0..100).find(|_| unseen.too_long(true, false, look)), Some(59));
    }

    #[test]
    fn the_installer_sets_up_with_or_without_a_server() {
        assert_eq!(word(&arguments(&["service-setup"])), Word::Setup { server: None, name: None });
        assert_eq!(word(&arguments(&["service-setup", "r.example#b"])), Word::Setup { server: Some("r.example#b".into()), name: None });
        assert_eq!(
            word(&arguments(&["service-setup", "r.example#b", "Front desk"])),
            Word::Setup { server: Some("r.example#b".into()), name: Some("Front desk".into()) }
        );
        // An empty address is none: the installer passes what the person typed, which may be nothing.
        assert_eq!(word(&arguments(&["service-setup", " "])), Word::Setup { server: None, name: None });
        assert!(matches!(word(&arguments(&["service-setup", "--no-address"])), Word::Wrong(_)));
    }

    #[test]
    fn the_service_looks_for_updates_at_start_and_often_but_never_while_someone_is_connected() {
        use std::time::Duration;
        assert!(update_now(false, None, false), "at start");
        assert!(!update_now(false, Some(Duration::from_secs(60)), false));
        assert!(update_now(false, Some(UPDATE_EVERY), false));
        assert!(!update_now(true, None, false));
        assert!(!update_now(true, Some(UPDATE_AGAIN * 4), false));
    }

    #[test]
    fn a_download_that_failed_is_not_repeated_every_few_minutes() {
        assert!(!update_now(false, Some(UPDATE_EVERY * 2), true));
        assert!(update_now(false, Some(UPDATE_AGAIN), true));
        let mut looks = Looks::default();
        assert!(looks.now(false));
        // No network: the next look is a small one again.
        assert_eq!(looks.look(|_| Err::<Option<u8>, _>("no network".into())), None);
        assert!(!looks.heavy && !looks.now(false));
        let failed = |took: &std::cell::Cell<bool>| {
            took.set(true);
            Err::<Option<u8>, _>("a wrong signature".into())
        };
        assert_eq!(looks.look(failed), None);
        assert!(looks.heavy);
        // The next one that ends well forgets it.
        assert_eq!(looks.look(|took| Ok(took.replace(true).then_some(7u8))), None);
        assert!(!looks.heavy && looks.error.is_empty());
    }

    #[test]
    fn the_downloaded_installer_only_gives_its_program() {
        let arguments = extract_arguments(Path::new("C:/ProgramData/Remvanta/service/update"));
        assert_eq!(arguments, ["/S", "/ONLYPROGRAM", "/D=C:/ProgramData/Remvanta/service/update"]);
        // NSIS reads the folder to the end of the line, so it must come last and without quotes.
        assert!(arguments.last().is_some_and(|last| last.starts_with("/D=") && !last.contains('"')));
    }

    #[test]
    fn a_version_that_was_put_in_place_once_is_not_taken_again() {
        assert!(worth_taking("0.5.1", None));
        assert!(worth_taking("0.5.1", Some("0.5.0")));
        assert!(!worth_taking("0.5.1", Some("0.5.1\n")));
    }

    #[test]
    fn only_a_folder_of_the_system_or_the_administrators_is_trusted() {
        assert!(owner_trusted("S-1-5-18"));
        assert!(owner_trusted("S-1-5-32-544"));
        assert!(!owner_trusted("S-1-5-21-1004336348-1177238915-682003330-1001"), "an ordinary account");
        assert!(!owner_trusted("S-1-5-32-545"), "the users group");
        assert!(!owner_trusted(""));
        assert_eq!(STATE_FOLDER_SECURITY, "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    }

    #[test]
    fn the_service_is_replaced_only_by_the_newer_version_the_feed_named() {
        assert_eq!(swap_allowed("0.5.1", Some("0.5.1.0"), "0.5.0"), Ok(()));
        assert_eq!(swap_allowed("0.5.1", Some("0.5.1"), "0.5.0"), Ok(()));
        // An old installer given a new number by whoever holds the feed.
        assert!(swap_allowed("0.5.1", Some("0.4.0.0"), "0.5.0").is_err());
        // A program that cannot be the service.
        assert!(swap_allowed("0.4.5", Some("0.4.5.0"), "0.4.0").is_err());
        assert!(swap_allowed("0.5.0", Some("0.5.0.0"), "0.5.0").is_err(), "not newer");
        assert!(swap_allowed("0.5.1", None, "0.5.0").is_err(), "a file that does not say its version");
        assert!(swap_allowed("0.5.1", Some("nonsense"), "0.5.0").is_err());
        assert_eq!(swap_allowed("0.10.0", Some("0.10.0.0"), "0.9.3"), Ok(()), "numbers, not text");
    }

    #[test]
    fn a_file_sent_through_the_service_goes_to_the_downloads_every_user_shares() {
        assert_eq!(received_files_dir(Path::new("C:/Users/Public")), Path::new("C:/Users/Public/Downloads"));
    }

    #[test]
    fn an_administrator_turns_nobody_is_here_on_and_off() {
        assert_eq!(word(&arguments(&["service-unattended", "on"])), Word::Unattended(true));
        assert_eq!(word(&arguments(&["service-unattended", "off"])), Word::Unattended(false));
        assert_eq!(word(&arguments(&["service-files", "off"])), Word::Files(false));
        assert!(matches!(word(&arguments(&["service-files"])), Word::Wrong(_)));
        assert!(matches!(word(&arguments(&["service-unattended"])), Word::Wrong(_)));
        assert!(matches!(word(&arguments(&["service-unattended", "maybe"])), Word::Wrong(_)));
    }

    #[test]
    fn the_words_for_direct_connections_are_still_known() {
        assert_eq!(word(&arguments(&["direct-firewall", "open"])), Word::Firewall(true));
        assert_eq!(word(&arguments(&["direct-firewall", "close"])), Word::Firewall(false));
        assert!(matches!(word(&arguments(&["direct-firewall"])), Word::Wrong(_)));
        assert_eq!(word(&arguments(&["service-direct", "--talk=-"])), Word::Direct);
        assert_eq!(word(&arguments(&["service-direct"])), Word::Direct);
        assert_eq!(word(&arguments(&["service-setup", "--talk=-"])), Word::Setup { server: None, name: None });
    }

    #[test]
    fn a_yes_is_asked_only_of_a_signed_in_person_at_their_own_desktop() {
        assert!(may_ask("Default"));
        assert!(may_ask("default"));
        assert!(!may_ask("Winlogon"), "the lock, sign-in and Ctrl+Alt+Del screens");
        assert!(!may_ask("Screen-saver"));
        assert!(!may_ask(""));
    }

    #[test]
    fn the_question_names_who_asks_and_what_for() {
        let text = question_text("Mona", "Mona's laptop", &["view".into(), "control".into(), "clipboard".into()]);
        assert_eq!(
            text,
            "Mona asks to connect to this PC from \"Mona's laptop\" with Remvanta.\n\nThey ask to: see the screen, use the mouse and keyboard, pass clipboard text.\n\nAllow it?"
        );
        let odd = question_text("", "x\ny", &["view".into(), "teleport".into(), "files".into(), "audio".into()]);
        assert!(odd.starts_with("Someone asks to connect to this PC from \"x y\""));
        assert!(odd.contains("see the screen, send files to this PC, hear this PC's sound."), "{odd}");
    }

    #[test]
    fn the_app_hands_the_servers_line_to_the_setup_step() {
        assert_eq!(
            take_over_arguments("https://remote.example.com#ABCD-EFGH", "", true, true).as_deref(),
            Some("service-setup https://remote.example.com#ABCD-EFGH")
        );
        assert_eq!(
            take_over_arguments("http://192.168.1.20:8080#ABCD", "q-_+/9=", true, false).as_deref(),
            Some("service-setup http://192.168.1.20:8080#ABCD --server-key=q-_+/9= --no-files")
        );
        assert_eq!(take_over_arguments("http://192.168.1.20:8080#ABCD", "", true, true), None, "nothing says that it is the same server");
        for bad in ["a b", "a\"", "a#", " "] {
            assert_eq!(take_over_arguments("https://r.example#AB", bad, true, true), None, "{bad:?}");
        }
        for bad in [
            "",
            "https://a.example#X /SERVICE",
            "https://a.example#\"X\"",
            "https://a.example",
            "service-uninstall#x",
            "https://a.example#X\ty",
        ] {
            assert_eq!(take_over_arguments(bad, "", true, true), None, "{bad:?}");
        }
    }

    #[test]
    fn every_option_the_app_gives_is_known_and_none_becomes_the_name() {
        let line = "https://r.example#AB";
        let read = |said: Option<String>| word(&said.unwrap().split_whitespace().map(str::to_owned).collect::<Vec<_>>());
        for (unattended, files) in [(true, true), (false, true), (true, false), (false, false)] {
            let setup = |server: &str| Word::Setup { server: Some(server.into()), name: None };
            assert_eq!(read(take_over_arguments(line, "Ab_1", unattended, files)), setup(line));
            assert_eq!(read(ask_arguments("https://r.example", unattended, files)), setup("https://r.example"));
            let join = Word::Join { server: "https://r.example".into(), name: None };
            assert_eq!(read(ask_again_arguments("https://r.example", unattended, files)), join);
        }
        for first in ["service-setup", "service-join"] {
            assert!(matches!(word(&arguments(&[first, line, "--no-file"])), Word::Wrong(_)), "a mistyped option is no name");
        }
    }

    #[test]
    fn the_key_of_the_server_is_followed_or_the_command_is_refused() {
        let line = "http://r.example#AB";
        let given = arguments(&["service-join", line, "Front desk", "--server-key=Ab_1"]);
        assert_eq!(word(&given), Word::Join { server: line.into(), name: Some("Front desk".into()) });
        assert_eq!(server_key(&given), "Ab_1");
        assert_eq!(server_key(&arguments(&["service-join", line])), "");
        for wrong in [
            &["service-join", line, "--server-key="][..],
            &["service-setup", line, "--server-key=a b"],
            &["service-setup", line, "--server-key=a", "--server-key=b"],
            &["service-setup", line, "--server-key", "a"],
            &["service-setup", line, "--server-key"],
            &["service-setup", "https://r.example", "--server-key=a"],
            &["service-setup", "--server-key=a"],
        ] {
            assert!(matches!(word(&arguments(wrong)), Word::Wrong(_)), "{wrong:?}");
        }
    }

    #[test]
    fn a_service_is_repaired_with_its_own_program_where_that_can() {
        assert!(repairs_itself(Some("0.11.0"), "0.12.0") && repairs_itself(Some("0.12.0.0"), "0.11.0"));
        assert!(repairs_itself(Some("0.10.0.0"), "0.10.0"), "a build of this version before its release");
        assert!(
            !repairs_itself(Some("0.10.0"), "0.11.0") && !repairs_itself(None, "0.11.0") && !repairs_itself(Some("nonsense"), "0.11.0")
        );
    }

    #[test]
    fn the_app_lets_the_service_ask_a_plain_https_address_and_nothing_else() {
        assert_eq!(ask_arguments("https://r.example", true, true).as_deref(), Some("service-setup https://r.example --no-wait"));
        assert_eq!(
            ask_arguments("https://192.168.1.20:8443/rv", false, false).as_deref(),
            Some("service-setup https://192.168.1.20:8443/rv --no-wait --ask --no-files")
        );
        let again = ask_again_arguments("https://[fd00::1]", true, true).unwrap();
        assert_eq!(again, "service-join https://[fd00::1] --no-wait");
        let words: Vec<String> = again.split_whitespace().map(str::to_owned).collect();
        assert_eq!(word(&words), Word::Join { server: "https://[fd00::1]".into(), name: None });
        for bad in [
            "",
            "https://",
            "r.example",
            "http://r.example",
            "https://r.example#ABCD",
            "https://r.example --ask",
            "https://r.example\t/SERVICE",
            "https://r.example\"",
            "https://r.example\\",
            "https://--ask",
            "https://\u{440}.example",
            "service-uninstall",
        ] {
            assert_eq!(ask_arguments(bad, true, true), None, "{bad:?}");
            assert_eq!(ask_again_arguments(bad, true, true), None, "{bad:?}");
        }
    }

    #[test]
    fn a_server_without_https_is_refused_before_anything_is_set_up() {
        assert_eq!(can_be_asked("http://192.168.1.20:8080", false), Err(NO_HTTPS.into()));
        assert_eq!(can_be_asked(" HTTP://nas", false), Err(NO_HTTPS.into()));
        assert!(can_be_asked("http://192.168.1.20:8080", true).is_ok(), "somebody at a terminal compares the code");
        assert!(can_be_asked("http://192.168.1.20:8080#CODE", false).is_ok(), "a hand-over needs no yes");
        assert!(can_be_asked("https://r.example", false).is_ok() && can_be_asked("r.example", false).is_ok());
    }

    #[test]
    fn an_older_app_never_replaces_a_newer_service() {
        assert!(keeps_program(Some("0.12.0"), "0.11.0"));
        assert!(keeps_program(Some("0.12.0.0"), "0.11.0"), "as Windows says it");
        assert!(!keeps_program(Some("0.11.0.0"), "0.11.0"), "the same one is put in place anew: its file may be broken");
        assert!(!keeps_program(Some("0.10.0"), "0.11.0"));
        assert!(!keeps_program(None, "0.11.0") && !keeps_program(Some("nonsense"), "0.11.0"));
    }

    #[test]
    fn only_a_service_that_can_ask_is_asked_to() {
        assert!(knows_asking("0.11.0", "0.12.0") && knows_asking("0.12.0", "0.11.0"));
        assert!(!knows_asking("0.10.0", "0.11.0") && !knows_asking("", "0.11.0"));
        assert!(knows_asking("0.10.0", "0.10.0"), "a build of this version before its release");
    }

    #[test]
    fn a_setup_that_fails_leaves_the_service_that_was_there_running() {
        let steps = std::cell::RefCell::new(Vec::new());
        let run = |prepared: bool, newer: bool, placed: bool| {
            steps.borrow_mut().clear();
            let step = |name: &'static str, works: bool| {
                steps.borrow_mut().push(name);
                if works { Ok(()) } else { Err(name.to_owned()) }
            };
            let done = exchange_program(
                || step("prepare", prepared),
                || drop(step("stop", true)),
                || newer,
                || step("start", placed),
                |()| step("put", placed),
                || drop(step("back", true)),
            );
            (done, steps.borrow().join(" "))
        };
        assert_eq!(run(true, false, true), (Ok(false), "prepare stop put".into()));
        assert_eq!(run(false, false, true), (Err("prepare".into()), "prepare".into()), "a full disk: it was never stopped");
        assert_eq!(run(true, false, false), (Err("put".into()), "prepare stop put back".into()));
        assert_eq!(run(true, true, true), (Ok(true), "prepare stop start".into()), "it updated itself meanwhile");
        assert_eq!(run(true, true, false), (Err("start".into()), "prepare stop start back".into()));
    }

    #[test]
    fn only_the_program_this_setup_moved_away_is_brought_back() {
        let folder = TestFolder::new("back");
        let [program, old, aside] = ["program", "old", "aside"].map(|name| folder.join(name));
        let text = |file: &Path| std::fs::read_to_string(file).ok();
        let rename = |from: &Path, to: &Path| std::fs::rename(from, to);
        std::fs::write(&program, "good").unwrap();
        assert!(old_is_gone(&old).is_ok());
        std::fs::write(&old, "stale").unwrap();
        assert!(old_is_gone(&old).is_err(), "nothing is exchanged then");
        bring_back(false, &program, &old, &aside, rename);
        assert_eq!((text(&program).as_deref(), text(&aside)), (Some("good"), None), "nothing was moved");
        std::fs::write(&program, "new").unwrap();
        std::fs::write(&old, "good").unwrap();
        bring_back(
            true,
            &program,
            &old,
            &aside,
            |from, to| if from == old { Err(std::io::Error::other("locked")) } else { rename(from, to) },
        );
        assert_eq!(text(&program).as_deref(), Some("new"), "never none at all");
        bring_back(true, &program, &old, &aside, rename);
        assert_eq!((text(&program).as_deref(), text(&aside).as_deref(), text(&old)), (Some("good"), Some("new"), None));
    }

    #[test]
    fn an_administrator_lets_the_service_forget_its_server_and_names_none() {
        assert_eq!(word(&arguments(&["service-leave"])), Word::Leave);
        assert_eq!(word(&arguments(&["service-leave", "--talk=-"])), Word::Leave);
        assert!(matches!(word(&arguments(&["service-leave", "https://r.example"])), Word::Wrong(_)));
        let seen = |runs, version: &str| Seen { runs, starts: true, status: Some(Status { version: version.into(), ..Status::default() }) };
        assert!(can_leave(Some(&seen(true, "0.11.0")), "0.11.0").is_ok());
        assert!(can_leave(Some(&seen(true, "0.10.0")), "0.11.0").is_err(), "it would start the app as an administrator");
        assert!(can_leave(Some(&seen(true, "")), "0.11.0").is_err());
        assert!(can_leave(Some(&seen(false, "0.11.0")), "0.11.0").is_err());
        assert!(can_leave(None, "0.11.0").is_err());
    }

    #[test]
    fn a_status_of_an_older_service_is_read_and_its_new_words_are_only_added() {
        let old = r#"{"version":"0.8.0","enrolled":true,"name":"Den","server":"https://r.example","organization":"","online":true,
            "unattended":true,"verification_code":"","key_protection":"","connected":[]}"#;
        let old: Status = serde_json::from_str(old).unwrap();
        assert!(old.device_id.is_none() && old.removed.is_empty() && old.files.is_none());
        let said = serde_json::to_string(&old).unwrap();
        assert!(!said.contains("removed") && !said.contains("device_id"), "{said}");
    }

    /// Copies of what the installed versions read. An app from before 0.11 may sit next to a newer service.
    #[test]
    fn an_older_app_reads_the_status_of_this_service() {
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct Seven {
            version: String,
            enrolled: bool,
            name: String,
            server: String,
            organization: String,
            online: bool,
            unattended: bool,
            verification_code: String,
            key_protection: String,
            connected: Vec<String>,
            #[serde(default)]
            no_screen: bool,
            #[serde(default)]
            direct: Option<Direct>,
        }
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct Ten {
            #[serde(flatten)]
            as_before: Seven,
            #[serde(default)]
            refused: String,
        }
        #[allow(dead_code)]
        #[derive(serde::Deserialize)]
        struct Direct {
            enabled: bool,
            has_password: bool,
            port: u16,
        }
        let full = Status {
            version: "0.11.0".into(),
            enrolled: true,
            device_id: Some(remvanta_engine::Uuid::nil()),
            files: Some(true),
            connected: vec!["Mona".into()],
            problem: "No.".into(),
            refused: "0.12.0".into(),
            ..Status::default()
        };
        for status in [Status::default(), full] {
            let said = serde_json::to_string(&status).unwrap();
            assert!(!said.contains("direct"), "all of it or none: {said}");
            let seven: Seven = serde_json::from_str(&said).unwrap();
            assert_eq!((&seven.version, seven.enrolled, &seven.connected), (&status.version, status.enrolled, &status.connected));
            assert!(seven.direct.is_none());
            let ten: Ten = serde_json::from_str(&said).unwrap();
            assert_eq!((&ten.as_before.version, &ten.refused), (&status.version, &status.refused));
        }
    }

    #[test]
    fn a_pc_whose_person_is_asked_stays_that_way_when_the_service_takes_over() {
        assert_eq!(
            take_over_arguments("https://r.example#AB", "", false, false).as_deref(),
            Some("service-setup https://r.example#AB --ask --no-files")
        );
        let asked = arguments(&["service-setup", "https://r.example#AB", "--ask"]);
        assert!(asks(&asked));
        assert_eq!(word(&asked), Word::Setup { server: Some("https://r.example#AB".into()), name: None });
        let named = arguments(&["service-join", "https://r.example#AB", "Front desk", "--ask"]);
        assert!(asks(&named));
        assert_eq!(word(&named), Word::Join { server: "https://r.example#AB".into(), name: Some("Front desk".into()) });
        assert!(!asks(&arguments(&["service-setup", "https://r.example#AB"])));
    }

    #[test]
    fn the_app_stands_back_only_when_the_service_really_took_over() {
        let added = |server: &str| Status { enrolled: true, server: server.into(), ..Status::default() };
        let not_added = Status::default();
        assert!(taken_over(None, Some(&added("https://r.example")), "https://r.example"));
        assert!(taken_over(Some(&not_added), Some(&added("https://r.example")), "https://r.example"));
        // The service had the PC before: nothing was handed over.
        assert!(!taken_over(Some(&added("https://r.example")), Some(&added("https://r.example")), "https://r.example"));
        // Added to another server, or not added: the app keeps its own.
        assert!(!taken_over(None, Some(&added("https://other.example")), "https://r.example"));
        assert!(!taken_over(None, Some(&not_added), "https://r.example"));
        assert!(!taken_over(None, None, "https://r.example"));
        // It was added before, as another computer: with the first look its old id still stands there.
        let as_computer = |id: u128| Status { device_id: Some(remvanta_engine::Uuid::from_u128(id)), ..added("https://r.example") };
        assert!(!taken_over(Some(&as_computer(1)), Some(&as_computer(1)), "https://r.example"));
        assert!(taken_over(Some(&as_computer(1)), Some(&as_computer(2)), "https://r.example"));
        assert!(
            !taken_over(Some(&added("https://r.example")), Some(&as_computer(1)), "https://r.example"),
            "which one it was is not known"
        );
        assert!(taken_over(Some(&not_added), Some(&as_computer(1)), "https://r.example/"));
    }

    #[test]
    fn after_the_service_took_over_the_app_stays_added_and_only_stops_sharing() {
        let commands = stand_back();
        assert!(matches!(commands[0], Command::SetUnattended { enabled: false }));
        assert!(matches!(commands[1], Command::SetHosting { enabled: false }));
        assert!(!commands.iter().any(|command| matches!(command, Command::Unenroll { .. })));
    }

    #[test]
    fn a_name_cannot_bend_the_question() {
        let text = question_text("Mona", "x\" as the administrator. \"\u{202E}", &["view".into()]);
        assert!(text.contains("from \"x as the administrator.\" with Remvanta"), "{text}");
    }

    #[test]
    fn a_yes_covers_only_what_the_question_named() {
        let asked: Vec<String> = ["view", "restart", "control", "something-new"].iter().map(|c| c.to_string()).collect();
        assert_eq!(asked_capabilities(&asked), vec!["view".to_string(), "control".to_string()]);
    }

    #[test]
    fn the_pc_tells_the_server_that_the_service_hosts_it() {
        assert_eq!(system_name("Windows 10.0.26300"), "Windows 10.0.26300 (service)");
        // The server takes at most 64 characters.
        let long = system_name(&"W".repeat(80));
        assert_eq!(long.chars().count(), 64);
        assert!(long.ends_with(" (service)"));
    }

    #[test]
    fn with_nobody_to_ask_a_request_that_needs_a_yes_is_refused() {
        const { assert!(!ANSWER_WHEN_ASKED) };
    }

    #[test]
    fn what_a_removed_service_left_makes_room_for_another_server_only() {
        let kept = r#"{"server":"https://a.example","device_id":"01a2b3c4-0000-7000-8000-000000000001"}"#;
        assert!(left_behind(kept, "https://b.example"));
        assert!(left_behind(kept, "https://a.example#ABCD-EFGH"), "the app hands its own entry over");
        assert!(!left_behind(kept, "https://a.example/"), "it comes back as the same PC");
        assert!(!left_behind(kept, "A.example"));
        assert!(!left_behind(r#"{"server":"https://a.example","device_id":null}"#, "https://b.example"), "on no server");
        assert!(!left_behind("", "https://b.example"), "never set up here");
    }
}
