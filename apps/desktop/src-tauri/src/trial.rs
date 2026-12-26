//! A new version is tried before it is installed (docs/adr/0019). The installed version
//! starts the new one as its child, next to itself, on a copy of what this computer saved,
//! and installs it only when it has shown that it works here. One that cannot start, or
//! that can no longer be reached, is never put in place, so nothing has to be undone.
//!
//! The app and the system service both do it this way. This file holds the decisions, the
//! memory of earlier tries, and the two ends of a trial; starting the right program is
//! `updater.rs`'s and the service's part.
//!
//! The words, the files and their fields are a promise between versions: the older one
//! starts, the newer one answers.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The first word of an app that is being tried. The folder of the trial follows.
pub const WORD: &str = "trial";

/// How long the new version has until it runs: a slow disk unpacks a package slowly.
const START: Duration = Duration::from_secs(180);
/// And then until everything works that worked before. Short, so that a version whose
/// sign-in fails does not make the server close its door to this address.
const REACH: Duration = Duration::from_secs(90);
/// It must stay so for this long.
const STEADY: Duration = Duration::from_secs(20);
/// A trial ends by itself after this, whatever became of the version that started it.
const LIFE: Duration = Duration::from_secs(300);
/// How long the installed version may take to connect before it is taken to be offline.
const SETTLE: Duration = Duration::from_secs(120);
/// How long a screen may be missing during a trial.
const DARK: Duration = Duration::from_secs(15);
/// After this long a version no longer waits for a better moment (`long_known`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const PATIENCE: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// How often a version is tried by itself, and the time between two tries.
const TRIES: u32 = 3;
const APART: Duration = Duration::from_secs(20 * 60 * 60);

/// What worked just before, and is asked of the new version. A computer that is not
/// connected asks for less: a release that repairs its connection must get in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// Connected to its server.
    pub online: bool,
    /// The service has a screen to share.
    pub screen: bool,
}

/// Whether it can be told what works on this computer. Right after a start it is not
/// connected yet, and a version tried then would be asked for too little. `added`: it is on
/// a server, or not known yet.
pub fn settled(added: bool, online: bool, waited: Duration) -> bool {
    !added || online || waited >= SETTLE
}

/// What the new version says about itself, in `works.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Works {
    pub version: String,
    /// Its core runs.
    pub running: bool,
    pub online: bool,
    /// Online, and it lets people in with nobody there. Set in `to_say` and nowhere else. The versions 0.8 to 0.10
    /// had direct connections, and one whose port was open takes no version that does not say this. A direct
    /// connection never asked anybody, so without that switch somebody would have to walk to the
    /// computer: the old version stays until it is on. It is said for as long as one of them may still update. `port_taken`, which they also read, is never
    /// said: they would take it for a yes on a computer that nobody could reach any more.
    pub listening: bool,
    /// Linux service: what is on the screen now cannot be shared, by any version.
    pub no_screen: bool,
    /// "Connect when nobody is here" is on. Only for `listening`, so it is not written down.
    #[serde(skip)]
    pub unattended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not known yet.
    Wait,
    Works,
    Failed(&'static str),
    /// Something else came in between. Says nothing about the version.
    CannotTell,
}

#[derive(Clone, Copy)]
struct Limits {
    start: Duration,
    reach: Duration,
    steady: Duration,
}

impl Limits {
    fn get() -> Limits {
        let test = |name: &str, or: Duration| crate::hooks::trial(name).and_then(|n| n.parse().ok()).map_or(or, Duration::from_secs);
        Limits { start: test("start", START), reach: test("reach", REACH), steady: test("steady", STEADY) }
    }
}

/// Watches one trial. The times given are those since it began.
struct Watch<'a> {
    version: &'a str,
    needs: Needs,
    limits: Limits,
    ran: Option<Duration>,
    good: Option<Duration>,
    /// Since when there has been no screen to share.
    dark: Option<Duration>,
}

impl Watch<'_> {
    fn look(&mut self, at: Duration, alive: bool, works: Option<&Works>) -> Verdict {
        if !alive {
            return Verdict::Failed("it ended by itself");
        }
        let Some(works) = works.filter(|works| works.running) else {
            self.good = None;
            return match self.ran {
                None if at > self.limits.start => Verdict::Failed("it did not start in time"),
                Some(ran) if at > ran + self.limits.reach => Verdict::Failed("it did not keep running"),
                _ => Verdict::Wait,
            };
        };
        if works.version != self.version {
            return Verdict::Failed("it is not the version that was offered");
        }
        if works.no_screen && self.needs.screen {
            // Between the sign-in screen and a desktop there is none for a moment.
            self.good = None;
            let dark = *self.dark.get_or_insert(at);
            return if at > dark + DARK { Verdict::CannotTell } else { Verdict::Wait };
        }
        self.dark = None;
        // Without a screen no version has a helper, and without one none is reached. Then it is
        // only asked to run.
        let online = works.online || works.no_screen;
        let ran = *self.ran.get_or_insert(at);
        if self.needs.online && !online {
            self.good = None;
            if at <= ran + self.limits.reach {
                return Verdict::Wait;
            }
            return Verdict::Failed("it did not connect to the server");
        }
        let good = *self.good.get_or_insert(at);
        if at >= good + self.limits.steady { Verdict::Works } else { Verdict::Wait }
    }
}

// ---------------------------------------------------------------- the memory

/// What is remembered about the version that was tried last, in `trial.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tries {
    pub version: String,
    pub tries: u32,
    /// When the last one began, in seconds since 1970.
    pub last: u64,
    /// When this version was first tried here.
    pub first: u64,
}

fn memory(folder: &Path) -> PathBuf {
    folder.join("trial.json")
}

pub fn remembered(folder: &Path) -> Option<Tries> {
    serde_json::from_slice(&std::fs::read(memory(folder)).ok()?).ok()
}

/// Whether this version has been here for so long that a screen which goes away in each of its
/// trials may not hold it back any more: somebody at the computer could do that for ever.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn long_known(tries: Option<&Tries>, offered: &str, now: u64) -> bool {
    tries.is_some_and(|tries| tries.version == offered && tries.first > 0 && now.saturating_sub(tries.first) >= PATIENCE.as_secs())
}

/// Whether this version was tried here and did not get in.
pub fn failed_before(tries: Option<&Tries>, offered: &str) -> bool {
    tries.is_some_and(|tries| tries.version == offered && tries.tries > 0)
}

/// Whether the offered version is tried now with nobody asking for it.
pub fn may_try(tries: Option<&Tries>, offered: &str, now: u64) -> bool {
    match tries.filter(|tries| tries.version == offered) {
        None => true,
        // A clock that was put back must not lock a version out until it has caught up.
        Some(tries) => tries.tries < TRIES && (now < tries.last || now - tries.last >= APART.as_secs()),
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

/// Remembers a try before it begins: one that is cut off, by a power cut or by the new
/// version itself, must count too.
fn begin(folder: &Path, version: &str, now: u64) -> std::io::Result<()> {
    write(folder, version, count(folder, version).saturating_add(1), now)
}

/// It could not be told whether this version works, for a reason that is not its own. That
/// does not count as a try, but it is not tried again at once either.
pub fn postpone(folder: &Path, version: &str, began: bool) {
    let tries = count(folder, version).saturating_sub(u32::from(began));
    if let Err(error) = write(folder, version, tries, now()) {
        remvanta_engine::note(&format!("update: that version {version} is tried later could not be written down: {error}"));
    }
}

fn count(folder: &Path, version: &str) -> u32 {
    remembered(folder).filter(|tries| tries.version == version).map_or(0, |tries| tries.tries)
}

/// On the disk when it returns, and never half a file.
fn write(folder: &Path, version: &str, tries: u32, last: u64) -> std::io::Result<()> {
    let first = remembered(folder).filter(|tries| tries.version == version && tries.first > 0).map_or(last, |tries| tries.first);
    let tries = Tries { version: version.into(), tries, last, first };
    let draft = folder.join("trial.new");
    let mut file = std::fs::File::create(&draft)?;
    std::io::Write::write_all(&mut file, &serde_json::to_vec(&tries)?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(draft, memory(folder))
}

/// The first three numbers of a version.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.trim().split('.').map(|part| part.parse().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

/// Whether one version is the other or a newer one. What is no version is neither.
pub fn at_least(version: &str, other: &str) -> bool {
    numbers(version).zip(numbers(other)).is_some_and(|(version, other)| version >= other)
}

/// At the start of a version that is installed: it got in, so its tries and those of older
/// ones are forgotten. Until then they count, also when it worked and could not be put in
/// place afterwards. What a
/// trial that was cut off left behind goes too: it holds a copy of this computer's key.
pub fn settle(state: &Path, memory: &Path, version: &str) {
    if remembered(memory).is_some_and(|tries| numbers(&tries.version) <= numbers(version)) {
        let _ = std::fs::remove_file(self::memory(memory));
    }
    if folder(state).exists() {
        remove_folder(&folder(state));
    }
}

// ---------------------------------------------------------------- the version that tries

/// The folder of a trial, inside the state folder `state`.
pub fn folder(state: &Path) -> PathBuf {
    state.join("trial")
}

/// The copy of this computer's state the new version works on.
pub fn copied_state(trial: &Path) -> PathBuf {
    trial.join("state")
}

/// The new version runs while this file is there. The service's helper is not a child of
/// the version that tries, so it looks here.
fn mark(trial: &Path) -> PathBuf {
    trial.join("run")
}

/// Where a service that is being tried writes the process id of its helper: a version that is
/// broken may leave it behind.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub fn helper_pid(trial: &Path) -> PathBuf {
    trial.join("helper.pid")
}

/// An empty folder for a trial, readable by nobody else.
pub fn make_folder(trial: &Path) -> std::io::Result<()> {
    remove_folder(trial);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(trial)
    }
    // The state folder around it already keeps others out, and hands that down.
    #[cfg(not(unix))]
    std::fs::create_dir(trial)
}

/// It holds a copy of this computer's key. Windows lets go of a program's file a moment
/// after the program has ended.
pub fn remove_folder(trial: &Path) {
    for _ in 0..20 {
        match std::fs::remove_dir_all(trial) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(Duration::from_millis(250)),
            _ => return,
        }
    }
    remvanta_engine::note(&format!("update: the folder of the trial could not be removed: {}", trial.display()));
}

/// Everything that can fail on this computer itself is done here, while the installed version
/// still runs as always: the try is written down and the state copied. When it fails,
/// nothing was stopped and nothing has to be started again. `state` is the installed
/// version's own state folder and `memory` the one that remembers the tries. The folder
/// `trial` is there already.
pub fn prepare(trial: &Path, state: &Path, memory: &Path, version: &str) -> Result<(), String> {
    begin(memory, version, now()).map_err(|error| format!("the try could not be written down: {error}"))?;
    remvanta_engine::copy_identity(state, &copied_state(trial))
        .map_err(|error| format!("{error:#}"))
        .and_then(|()| std::fs::write(mark(trial), "").map_err(|error| error.to_string()))
        .inspect_err(|_| postpone(memory, version, true))
}

/// Tries `program`, which says it is `version`, after `prepare`, with the core of the
/// installed version stopped. Gives what came of it: never `Wait`. `stop` ends the trial early.
pub fn run(program: &mut Command, trial: &Path, memory: &Path, version: &str, needs: Needs, stop: &dyn Fn() -> bool) -> Verdict {
    remvanta_engine::note(&format!("update: trying version {version} before it is installed"));
    let verdict = match start(program) {
        Err(error) => {
            remvanta_engine::note(&format!("update: version {version} could not be started: {error}"));
            Verdict::Failed("it could not be started")
        }
        Ok(child) => watch(child, trial, Watch { version, needs, limits: Limits::get(), ran: None, good: None, dark: None }, stop),
    };
    match &verdict {
        Verdict::Works => remvanta_engine::note(&format!("update: version {version} works on this computer")),
        Verdict::CannotTell | Verdict::Wait => {
            remvanta_engine::note(&format!("update: whether version {version} works could not be told, it is tried again later"));
            postpone(memory, version, true);
        }
        Verdict::Failed(why) => {
            remvanta_engine::note(&format!("update: version {version} does not work on this computer and is not installed: {why}"));
            for line in last_lines(&copied_state(trial)) {
                remvanta_engine::note(&format!("update: it said: {line}"));
            }
        }
    }
    verdict
}

fn start(program: &mut Command) -> std::io::Result<Child> {
    program.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut tries = 0;
    loop {
        match program.spawn() {
            // The file was written a moment ago, and a program started from another thread
            // just then may still hold it.
            Err(error) if error.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}

fn watch(mut child: Child, trial: &Path, mut watch: Watch, stop: &dyn Fn() -> bool) -> Verdict {
    let started = Instant::now();
    let (mut looked, mut clock) = (started, SystemTime::now());
    let verdict = loop {
        // The computer slept in between: the connections of any version are gone then.
        // (Linux and macOS leave that time out of the one, and only the clock on the wall shows it.)
        let pause = clock.elapsed().unwrap_or_default().max(looked.elapsed());
        if stop() || pause > Duration::from_secs(30) {
            break Verdict::CannotTell;
        }
        (looked, clock) = (Instant::now(), SystemTime::now());
        let alive = matches!(child.try_wait(), Ok(None));
        let works = std::fs::read(trial.join("works.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        match watch.look(started.elapsed(), alive, works.as_ref()) {
            Verdict::Wait => std::thread::sleep(Duration::from_millis(250)),
            verdict => break verdict,
        }
    };
    // It ends by itself once its input closes: a packaged app has another process around it,
    // and ending only that one would leave the app behind.
    let _ = std::fs::remove_file(mark(trial));
    drop(child.stdin.take());
    let asked = Instant::now();
    while matches!(child.try_wait(), Ok(None)) && asked.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    verdict
}

/// The end of the log the new version wrote, for the log of the one that stays: its own is
/// removed with the trial.
fn last_lines(state: &Path) -> Vec<String> {
    let read = |file: PathBuf| {
        let text = String::from_utf8_lossy(&std::fs::read(file).unwrap_or_default()).into_owned();
        let lines: Vec<String> = text.lines().map(|line| line.chars().filter(|c| !c.is_control()).take(300).collect()).collect();
        lines[lines.len().saturating_sub(6)..].to_vec()
    };
    let name = Path::new("logs").join("remvanta.log");
    [read(state.join("service").join(&name)), read(state.join(name))].concat()
}

/// The environment for the new version: this one's, without what the package this one runs
/// from added for itself. With it, a library the new package lacks would be found in the old.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // tested on every system, used on one
pub fn environment(own: impl Iterator<Item = (String, String)>, package: Option<&str>) -> Vec<(String, String)> {
    let Some(package) = package.filter(|package| package.len() > 1) else { return own.collect() };
    own.filter(|(name, _)| !matches!(name.as_str(), "APPDIR" | "APPIMAGE" | "ARGV0" | "OWD"))
        .filter_map(|(name, value)| {
            if !value.contains(package) {
                return Some((name, value));
            }
            let kept: Vec<&str> = value.split(':').filter(|part| !part.is_empty() && !part.contains(package)).collect();
            (!kept.is_empty()).then(|| (name, kept.join(":")))
        })
        .collect()
}

// ---------------------------------------------------------------- the version that is tried

/// Called first of all by a version that is being tried: it ends when the version that
/// started it is gone or has seen enough, and after five minutes whatever happens.
/// `end` is how it ends itself; it has a few seconds for that.
pub fn stay(end: impl FnOnce() + Send + 'static) {
    crate::hooks::trial_break();
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        end();
        std::thread::sleep(Duration::from_secs(8));
        std::process::exit(0);
    });
    end_in_time();
}

fn end_in_time() {
    std::thread::spawn(|| {
        std::thread::sleep(LIFE);
        std::process::exit(0);
    });
}

/// The same for the helper of a service that is being tried, which has no such input.
#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub fn stay_marked(trial: &Path) {
    let mark = mark(trial);
    std::thread::spawn(move || {
        while mark.exists() {
            std::thread::sleep(Duration::from_millis(250));
        }
        std::process::exit(0);
    });
    end_in_time();
}

/// What is written down. `broken`: how a test makes this version a bad one.
fn to_say(works: &Works, broken: impl FnOnce(&mut Works)) -> Works {
    let mut works = works.clone();
    broken(&mut works);
    // With nobody there, a computer that is reached by its address needs a way in with nobody there.
    works.listening = works.online && works.unattended;
    works
}

/// Says how it stands, in one step, so the reader never finds half a file.
pub fn tell(trial: &Path, works: &Works) {
    let works = to_say(works, crate::hooks::trial_says);
    let draft = trial.join("works.new");
    // Windows refuses to replace a file that is being read just then.
    for _ in 0..20 {
        let written = std::fs::write(&draft, serde_json::to_vec(&works).unwrap_or_default());
        if written.and_then(|()| std::fs::rename(&draft, trial.join("works.json"))).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits { start: START, reach: REACH, steady: STEADY };

    fn watching(needs: Needs) -> Watch<'static> {
        Watch { version: "0.8.0", needs, limits: LIMITS, ran: None, good: None, dark: None }
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(at_least("0.10.0", "0.9.3") && at_least("0.11.0", "0.11.0") && at_least("0.11.0.0", "0.11.0"));
        assert!(!at_least("0.10.0", "0.11.0"));
        assert!(!at_least("", "0.11.0") && !at_least("0.11.0", "") && !at_least("dev", "dev"));
    }

    fn works() -> Works {
        Works { version: "0.8.0".into(), running: true, online: true, ..Works::default() }
    }

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    const BOTH: Needs = Needs { online: true, screen: true };

    #[test]
    fn a_version_works_when_what_worked_before_works_for_a_while() {
        let mut watch = watching(BOTH);
        assert_eq!(watch.look(at(1), true, None), Verdict::Wait);
        assert_eq!(watch.look(at(5), true, Some(&works())), Verdict::Wait);
        assert_eq!(watch.look(at(24), true, Some(&works())), Verdict::Wait);
        assert_eq!(watch.look(at(25), true, Some(&works())), Verdict::Works);
    }

    #[test]
    fn a_connection_that_comes_and_goes_starts_the_count_again() {
        let mut watch = watching(BOTH);
        watch.look(at(5), true, Some(&works()));
        assert_eq!(watch.look(at(20), true, Some(&Works { online: false, ..works() })), Verdict::Wait);
        assert_eq!(watch.look(at(30), true, Some(&works())), Verdict::Wait);
        assert_eq!(watch.look(at(49), true, Some(&works())), Verdict::Wait);
        assert_eq!(watch.look(at(50), true, Some(&works())), Verdict::Works);
    }

    #[test]
    fn a_version_that_ends_or_never_starts_has_failed() {
        assert!(matches!(watching(BOTH).look(at(1), false, None), Verdict::Failed(_)));
        assert!(matches!(watching(BOTH).look(at(1), false, Some(&works())), Verdict::Failed(_)), "it worked and then fell over");
        assert_eq!(watching(BOTH).look(START, true, None), Verdict::Wait);
        assert!(matches!(watching(BOTH).look(START + at(1), true, None), Verdict::Failed(_)));
        assert!(matches!(watching(BOTH).look(START + at(1), true, Some(&Works::default())), Verdict::Failed(_)));
        let mut stopped = watching(BOTH);
        stopped.look(at(5), true, Some(&works()));
        assert!(matches!(stopped.look(at(96), true, Some(&Works { running: false, ..works() })), Verdict::Failed(_)));
    }

    #[test]
    fn a_version_that_cannot_be_reached_has_failed_but_only_if_this_computer_was() {
        let lost = Works { online: false, ..works() };
        let mut watch = watching(BOTH);
        assert_eq!(watch.look(at(10), true, Some(&lost)), Verdict::Wait);
        assert_eq!(watch.look(at(100), true, Some(&lost)), Verdict::Wait);
        assert!(matches!(watch.look(at(101), true, Some(&lost)), Verdict::Failed(_)));
        let mut offline = watching(Needs::default());
        offline.look(at(5), true, Some(&lost));
        assert_eq!(offline.look(at(25), true, Some(&lost)), Verdict::Works, "a repair of the connection must get in");
    }

    #[test]
    fn a_computer_that_just_started_gets_time_to_connect_first() {
        assert!(!settled(true, false, at(119)));
        assert!(settled(true, true, at(0)));
        assert!(settled(true, false, at(120)), "the server is away: that is no reason to stay on an old version");
        assert!(settled(false, false, at(0)), "on no server");
    }

    #[test]
    fn a_trial_is_over_before_it_ends_by_itself() {
        assert!(START + REACH + STEADY < LIFE);
    }

    #[test]
    fn only_the_version_that_was_offered_gets_in() {
        assert!(matches!(watching(BOTH).look(at(5), true, Some(&Works { version: "0.7.4".into(), ..works() })), Verdict::Failed(_)));
    }

    #[test]
    fn a_screen_that_went_away_says_nothing_about_the_version() {
        let gone = Works { online: false, no_screen: true, ..works() };
        let mut watch = watching(BOTH);
        assert_eq!(watch.look(at(5), true, Some(&gone)), Verdict::Wait);
        assert_eq!(watch.look(at(20), true, Some(&gone)), Verdict::Wait);
        assert_eq!(watch.look(at(21), true, Some(&gone)), Verdict::CannotTell);
        let mut change = watching(BOTH);
        change.look(at(5), true, Some(&gone));
        change.look(at(9), true, Some(&works()));
        assert_eq!(change.look(at(29), true, Some(&works())), Verdict::Works, "someone signed in meanwhile");
        let mut patient = watching(Needs { screen: false, ..BOTH });
        patient.look(at(5), true, Some(&gone));
        assert_eq!(patient.look(at(25), true, Some(&gone)), Verdict::Works, "after two weeks it is not held back, nor blamed");
        let mut never = watching(Needs::default());
        never.look(at(5), true, Some(&gone));
        assert_eq!(never.look(at(25), true, Some(&gone)), Verdict::Works, "there was none before either");
    }

    /// What 0.8 to 0.10 read in `works.json`, and what they ask of it: a copy of their code.
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct OldWorks {
        version: String,
        running: bool,
        online: bool,
        listening: bool,
        port_taken: bool,
        no_screen: bool,
    }

    /// Whether they take a version that says this. `online`, `listening`: what they do themselves.
    fn an_old_version_takes(online: bool, listening: bool, said: &str) -> bool {
        let works: OldWorks = serde_json::from_str(said).unwrap();
        works.running
            && works.version == "0.11.0"
            && (!online || works.online || works.no_screen)
            && (!listening || works.listening || works.port_taken || works.no_screen)
    }

    #[test]
    fn the_versions_with_direct_connections_take_this_one_where_it_is_reached() {
        let folder = scratch("old");
        let said = |online: bool, unattended: bool| {
            tell(&folder, &Works { version: "0.11.0".into(), running: true, online, unattended, ..Works::default() });
            std::fs::read_to_string(folder.join("works.json")).unwrap()
        };
        let (connected, alone, asks) = (said(true, true), said(false, true), said(true, false));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(an_old_version_takes(true, true, &connected), "its port was open");
        assert!(an_old_version_takes(true, false, &connected) && an_old_version_takes(false, true, &connected));
        assert!(!an_old_version_takes(true, false, &alone));
        assert!(!an_old_version_takes(false, true, &alone), "it was reached by its address only: nobody would reach it any more");
        assert!(an_old_version_takes(false, false, &alone));
        assert!(!an_old_version_takes(true, true, &asks), "reached by its address with nobody there, and the server would ask somebody");
        assert!(an_old_version_takes(true, false, &asks), "it was asked before too");
        for text in [&connected, &alone] {
            let said: serde_json::Value = serde_json::from_str(text).unwrap();
            let mut names: Vec<_> = said.as_object().unwrap().keys().cloned().collect();
            names.sort();
            assert_eq!(names.join(" "), "listening no_screen online running version");
            assert_eq!(said["listening"], said["online"]);
        }
    }

    #[test]
    fn a_version_that_is_broken_on_purpose_is_so_for_the_old_ones_too() {
        let said = to_say(&works(), |works| works.online = false);
        assert!(!said.online && !said.listening);
        let said = to_say(&Works { listening: true, online: false, unattended: true, ..works() }, |_| {});
        assert!(!said.listening, "it follows the connection, whatever was set");
        assert!(to_say(&Works { unattended: true, ..works() }, |_| {}).listening);
        assert!(!to_say(&works(), |_| {}).listening);
    }

    fn tries(tries: u32, last: u64) -> Tries {
        Tries { version: "0.8.0".into(), tries, last, first: last }
    }

    #[test]
    fn a_version_is_tried_three_times_most_of_a_day_apart() {
        let day = APART.as_secs();
        assert!(may_try(None, "0.8.0", 1_000));
        assert!(!may_try(Some(&tries(1, 1_000)), "0.8.0", 1_000 + day - 1));
        assert!(may_try(Some(&tries(2, 1_000)), "0.8.0", 1_000 + day));
        assert!(!may_try(Some(&tries(3, 1_000)), "0.8.0", 1_000 + day * 100));
        assert!(may_try(Some(&tries(3, 1_000)), "0.8.1", 1_001), "a newer version starts anew");
        assert!(may_try(Some(&tries(1, 9_000_000)), "0.8.0", 1_000), "the clock was put back");
        assert!(failed_before(Some(&tries(1, 0)), "0.8.0"));
        assert!(!failed_before(Some(&tries(1, 0)), "0.8.1"));
    }

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("remvanta-trial-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_try_counts_from_its_beginning() {
        let folder = scratch("memory");
        begin(&folder, "0.8.0", 5).unwrap();
        begin(&folder, "0.8.0", 6).unwrap();
        assert_eq!(remembered(&folder), Some(Tries { first: 5, ..tries(2, 6) }));
        let old = remembered(&folder);
        assert!(!long_known(old.as_ref(), "0.8.0", 6));
        assert!(long_known(old.as_ref(), "0.8.0", 5 + PATIENCE.as_secs()));
        assert!(!long_known(old.as_ref(), "0.8.1", 5 + PATIENCE.as_secs()));
        begin(&folder, "0.8.1", 7).unwrap();
        assert_eq!(remembered(&folder).map(|t| t.tries), Some(1));
        settle(&folder, &folder, "0.8.0");
        assert!(remembered(&folder).is_some(), "the version before still runs");
        postpone(&folder, "0.8.1", true);
        assert_eq!(remembered(&folder).map(|t| t.tries), Some(0), "that one says nothing about the version");
        assert!(!may_try(remembered(&folder).as_ref(), "0.8.1", now()), "but it is not tried again at once");
        assert!(!failed_before(remembered(&folder).as_ref(), "0.8.1"));
        settle(&folder, &folder, "0.10.0");
        assert!(remembered(&folder).is_none(), "a newer one got in");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_that_is_no_program_is_a_failed_try_and_a_stopped_trial_is_none() {
        let state = scratch("run");
        let trial = folder(&state);
        make_folder(&trial).unwrap();
        let file = trial.join("new.exe");
        std::fs::write(&file, "not a program").unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        prepare(&trial, &state, &state, "0.8.0").unwrap();
        let verdict = run(&mut Command::new(&file), &trial, &state, "0.8.0", BOTH, &|| false);
        assert!(matches!(verdict, Verdict::Failed(_)), "{verdict:?}");
        assert!(failed_before(remembered(&state).as_ref(), "0.8.0"));
        // A program that would run on, stopped at once.
        #[cfg(unix)]
        {
            prepare(&trial, &state, &state, "0.8.1").unwrap();
            let verdict = run(Command::new("cat").arg("-"), &trial, &state, "0.8.1", BOTH, &|| true);
            assert_eq!(verdict, Verdict::CannotTell);
            assert!(!failed_before(remembered(&state).as_ref(), "0.8.1"));
        }
        remove_folder(&trial);
        assert!(!trial.exists());
        std::fs::remove_dir_all(&state).unwrap();
    }

    #[test]
    fn the_new_package_does_not_lean_on_the_old_one() {
        let own = [
            ("HOME", "/home/a"),
            ("APPDIR", "/tmp/.mount_a"),
            ("APPIMAGE", "/home/a/R.AppImage"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_a/usr/lib:/opt/lib"),
            ("GTK_PATH", "/tmp/.mount_a/usr/lib/gtk-3.0"),
            ("PATH", "/usr/bin:/bin"),
        ];
        let own = || own.iter().map(|(name, value)| (name.to_string(), value.to_string()));
        let given: std::collections::HashMap<_, _> = environment(own(), Some("/tmp/.mount_a")).into_iter().collect();
        assert_eq!(given.len(), 3);
        assert_eq!(given["LD_LIBRARY_PATH"], "/opt/lib");
        assert_eq!(given["PATH"], "/usr/bin:/bin");
        assert_eq!(environment(own(), None).len(), 6);
    }
}
