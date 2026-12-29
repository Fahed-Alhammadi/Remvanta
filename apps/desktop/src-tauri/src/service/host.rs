//! The helper's work, the same on every system that has the service: it runs the core with
//! the computer's own identity, shows who is connected, asks the person at the PC when a
//! yes is needed, and carries out what an administrator left for it.
//!
//! What differs per system (how the banner is drawn, how a person is asked, whose desktop
//! is in front) comes in through `Seat`.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use remvanta_engine::{Command, Config, Engine, Event, Uuid};

use super::Status;

/// What the helper needs from the system it runs on.
pub trait Seat {
    /// Shows this text on the screen while someone is connected; None takes it away.
    fn banner(&self, text: Option<String>);
    /// True once after a person at the PC clicked the banner.
    fn banner_clicked(&self) -> bool;
    /// True for as long as the banner can be shown nowhere, after some seconds of that. No session may go on then.
    fn banner_unseen(&self) -> bool {
        false
    }
    /// Whether a signed-in person's own desktop is in front, where they can be asked.
    fn own_desk(&self) -> bool;
    /// Puts the question to the person at the PC and sends the answer. No answer is a no.
    fn ask(&self, session_id: Uuid, text: String, answers: mpsc::Sender<(Uuid, bool)>);
    /// Whether the helper should end: the service that started it is gone.
    fn gone(&self) -> bool {
        false
    }
}

/// Where the helper finds and leaves things.
pub struct Places {
    /// The computer's own folder: requests of an administrator arrive here.
    pub folder: PathBuf,
    /// The note that holds updates back while someone is connected.
    pub busy: PathBuf,
    /// What the app of any user may read about the service.
    pub status: PathBuf,
    /// The version this program says it is.
    pub version: &'static str,
}

/// A request an administrator left in the computer's folder, carried out once.
fn take_wish(folder: &Path, engine: &Engine) {
    let wish = folder.join("set.json");
    let Ok(text) = std::fs::read_to_string(&wish) else { return };
    for (command, said) in wished(&serde_json::from_str(&text).unwrap_or_default()) {
        remvanta_engine::note(&format!("helper: an administrator {said}"));
        engine.send(command);
    }
    let _ = std::fs::remove_file(&wish);
}

/// What a request asks of the core, and how the log names it.
fn wished(value: &serde_json::Value) -> Vec<(Command, &'static str)> {
    let mut wishes = Vec::new();
    if let Some(enabled) = value["unattended"].as_bool() {
        let said = if enabled { "turned on connections with nobody here" } else { "turned off connections with nobody here" };
        wishes.push((Command::SetUnattended { enabled }, said));
    }
    if let Some(enabled) = value["files"].as_bool() {
        wishes.push((Command::SetFiles { enabled }, if enabled { "turned on files" } else { "turned off files" }));
    }
    if value["leave"] == true {
        wishes.push((Command::Unenroll { quiet: false }, "took this PC off its server"));
    }
    wishes
}

/// Writes what the app may read, in one step, so a reader never finds half a file.
pub fn write_status(file: &Path, status: &Status) -> bool {
    let draft = file.with_extension("new");
    std::fs::write(&draft, serde_json::to_vec(status).unwrap_or_default()).is_ok() && std::fs::rename(&draft, file).is_ok()
}

/// Writes a file in one step: whoever looks for it finds all of it or nothing.
fn put(file: &Path, text: &str) -> std::io::Result<()> {
    let draft = file.with_extension("new");
    std::fs::write(&draft, text).and_then(|()| std::fs::rename(&draft, file))
}

fn tell_status(file: &Path, status: &Status, told: &mut Option<Status>) {
    if told.as_ref() != Some(status) && write_status(file, status) {
        *told = Some(status.clone());
    }
}

/// An administrator's `service-join` that waits for its answer.
struct Joining {
    since: Instant,
    /// Which computer it was for its server, if it was one. Only another one is a success: the PC may
    /// be added already, and stays the old computer until the yes.
    was: Option<Uuid>,
    /// How "connect when nobody is here" was asked to be.
    unattended: bool,
    /// It waits for a person who accepts the PC on the server's web page.
    asks: bool,
    /// The mark its request carries, so that no other request answers for it.
    request: String,
    /// The code was passed on to the administrator's command.
    told: bool,
    /// The server said yes, and the command was told to ask the person for the last word.
    confirming: bool,
    /// What the core complained about since. It counts once the core stopped asking.
    problem: String,
}

/// Whether the PC was added with this request. `is`: which computer it is now for its server. A PC
/// that was added before says so until the yes, and then it is another one.
fn added(joining: &Joining, is: Option<Uuid>, unattended: bool) -> bool {
    is.is_some() && is != joining.was && if joining.asks { joining.told } else { unattended == joining.unattended }
}

/// Longer than a server keeps a request: the core's own answer comes first.
const ASKING_AT_MOST: Duration = Duration::from_secs(17 * 60);

/// Before the pasted line went, the word for it was "line". An older command may still say so.
fn asked_server(wish: &serde_json::Value) -> Option<&str> {
    wish["server"].as_str().or_else(|| wish["line"].as_str())
}

/// What the core is told to do for a request. `mark`: what an asking one carries.
fn join_command(value: &serde_json::Value, mark: &str) -> Option<Command> {
    let server = asked_server(value)?.to_owned();
    let name = value["name"].as_str().unwrap_or_default().to_owned();
    let unattended = value["unattended"].as_bool().unwrap_or(true);
    Some(if super::hands_over(&server) {
        // An app from before 0.11 names no key.
        let server_key = value["server_key"].as_str().unwrap_or_default().to_owned();
        Command::Join { line: server, name, unattended, server_key }
    } else {
        Command::AskToJoin { server, name, unattended, request: mark.to_owned() }
    })
}

fn start_join(engine: &Engine, value: &serde_json::Value, was: Option<Uuid>, works: bool) -> Option<Joining> {
    let request = Uuid::new_v4().simple().to_string();
    let command = join_command(value, &request)?;
    let (asks, unattended) = match &command {
        Command::AskToJoin { unattended, .. } => (true, *unattended),
        Command::Join { unattended, .. } => (false, *unattended),
        _ => return None,
    };
    // Before the PC can be reached at all. Not on one that is added and works: there the request is refused, and
    // nothing may change.
    if value["files"] == false && !works {
        engine.send(Command::SetFiles { enabled: false });
    }
    engine.send(command);
    Some(Joining { since: Instant::now(), was, unattended, asks, request, told: false, confirming: false, problem: String::new() })
}

/// A PC that is added may be added anew only once its server has refused it or keeps it as an app only,
/// and a helper that has just started does not know that yet. The request waits for it.
#[derive(Default)]
struct Before {
    since: Option<Instant>,
}

impl Before {
    /// A server that knows no reason is believed after its third no, which takes about 40 seconds.
    const AT_MOST: Duration = Duration::from_secs(45);

    fn waits(&mut self, status: &Status, now: Instant) -> bool {
        let known = !status.version.is_empty() && (!status.enrolled || status.online || !status.removed.is_empty());
        if known || now.duration_since(*self.since.get_or_insert(now)) >= Self::AT_MOST {
            self.since = None;
            return false;
        }
        true
    }
}

fn take_join(folder: &Path, engine: &Engine, waiting: &mut Option<Joining>, before: &mut Before, status: &mut Status) {
    let request = folder.join("join.json");
    let Ok(text) = std::fs::read_to_string(&request) else {
        *before = Before::default();
        return;
    };
    // What came of the last try counts no more.
    status.problem = String::new();
    let wish: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if before.waits(status, Instant::now()) {
        return;
    }
    let _ = std::fs::remove_file(&request);
    if let Some(joining) = start_join(engine, &wish, status.device_id, status.enrolled && status.removed.is_empty()) {
        *waiting = Some(joining);
    }
}

/// The administrator's last word on a server without https.
fn take_confirm(folder: &Path, engine: &Engine) {
    let word = folder.join("confirm.json");
    let Ok(text) = std::fs::read_to_string(&word) else { return };
    let _ = std::fs::remove_file(&word);
    let word: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let code = word["code"].as_str().unwrap_or_default().to_owned();
    engine.send(if word["same"] == true { Command::ConfirmAsking { code } } else { Command::StopAsking });
}

/// Asks the person at the terminal. No answer at all is not a no: it says that nobody could be asked.
pub fn same_code_typed(code: &str) -> Result<bool, String> {
    println!("{} Type yes:", same_code_question(code));
    let mut word = String::new();
    match std::io::stdin().read_line(&mut word) {
        Ok(read) if read > 0 => Ok(matches!(word.trim().to_ascii_lowercase().as_str(), "yes" | "y")),
        _ => Err("Nobody could be asked whether the code is the same. Run this in a terminal.".into()),
    }
}

/// Over plain http anybody on the network could have said yes in the server's name.
pub fn same_code_question(code: &str) -> String {
    format!("The server says yes, but its address has no https. Did you accept this PC on its web page, and was the code there {code}?")
}

fn answer_join(folder: &Path, value: serde_json::Value) {
    let _ = put(&folder.join("join-result.json"), &value.to_string());
}

/// What an administrator's command leaves for the helper to add the PC. `arguments`: the command's own.
fn join_request(server: &str, name: Option<&str>, ask: bool, arguments: &[String]) -> serde_json::Value {
    // "line" is what the service up to 0.10 reads: it can still be the one that runs.
    serde_json::json!({ "server": server, "line": server, "name": name.unwrap_or_default(), "unattended": !ask,
        "files": !arguments.iter().any(|word| word == super::NO_FILES), "server_key": super::server_key(arguments) })
}

/// Adds the computer to a server. The helper does it, not the administrator's command:
/// the computer's key belongs to the service's account. `ask`: the PC is added with
/// "connect when nobody is here" off. Without `wait` it is done once the PC has asked. `same` puts the
/// question whether the web page shows this code to the person who runs the command.
pub fn join(
    folder: &Path,
    server: &str,
    name: Option<&str>,
    ask: bool,
    wait: bool,
    same: impl Fn(&str) -> Result<bool, String>,
) -> Result<String, String> {
    super::can_be_asked(server, wait)?;
    let (request, answer) = (folder.join("join.json"), folder.join("join-result.json"));
    let _ = std::fs::remove_file(&answer);
    let _ = std::fs::remove_file(folder.join("confirm.json"));
    let wish = join_request(server, name, ask, &std::env::args().collect::<Vec<_>>());
    put(&request, &wish.to_string()).map_err(|e| format!("{}: {e} (run this as an administrator)", request.display()))?;
    // The helper may first have to hear whether the server still knows this PC (`Before`).
    let mut until = Instant::now() + Before::AT_MOST + Duration::from_secs(45);
    while Instant::now() < until {
        if let Ok(text) = std::fs::read_to_string(&answer) {
            let _ = std::fs::remove_file(&answer);
            let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            if let Some(code) = value["code"].as_str() {
                let said = format!("Open your server's web page and accept this PC when it shows the same code: {code}");
                if !wait {
                    return Ok(said);
                }
                println!("{said}");
                until = Instant::now() + ASKING_AT_MOST;
                continue;
            }
            if let Some(code) = value["confirm"].as_str() {
                if !wait {
                    return Err(super::NO_HTTPS.into());
                }
                let word = same(code);
                let said = serde_json::json!({ "same": matches!(word, Ok(true)), "code": code }).to_string();
                put(&folder.join("confirm.json"), &said).map_err(|e| e.to_string())?;
                word?;
                until = Instant::now() + Duration::from_secs(60);
                continue;
            }
            return match value["ok"].as_bool() {
                Some(true) => Ok(format!("This PC is added as \"{}\".", value["name"].as_str().unwrap_or_default())),
                _ => Err(value["error"].as_str().unwrap_or("The PC could not be added.").to_string()),
            };
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = std::fs::remove_file(&request);
    Err("The service did not answer. Is someone's session, or the sign-in screen, on this PC's screen?".into())
}

/// One of the administrator's switches: `unattended` ("connect when nobody is here") or `files`. The
/// helper holds the PC's identity, so the wish is left for it, as with adding the PC. `stands`: whether the
/// helper says that the switch is as asked. `at_most`: how long each of the two steps may take.
pub fn set(folder: &Path, what: &str, on: bool, stands: impl Fn() -> bool, at_most: Duration) -> Result<String, String> {
    let failed = folder.join(NOT_KEPT);
    let _ = std::fs::remove_file(&failed);
    leave_wish(folder, &serde_json::json!({ what: on }), at_most)?;
    if !comes_true(stands, at_most) {
        return Err("The service does not say that the switch has changed. Its log may say why.".into());
    }
    // The core says that first, and then how it stands now.
    if let Ok(why) = std::fs::read_to_string(&failed) {
        let _ = std::fs::remove_file(&failed);
        return Err(format!("The switch could not be saved, so it may be as before after a restart. {why}"));
    }
    Ok(match (what, on) {
        ("files", true) => "Whoever connects can use the files of the person signed in here.",
        ("files", false) => "Nobody who connects can use files on this PC.",
        (_, true) => "People in this PC's group can connect when nobody is here.",
        (_, false) => "Nobody connects to this PC without a yes from a person signed in here.",
    }
    .into())
}

/// Where the helper says that a switch could not be saved.
const NOT_KEPT: &str = "set-failed";

/// Whether the service says that one of the switches is so. Without a version it has not said anything yet.
pub fn stands(status: Option<&Status>, what: &str, on: bool) -> bool {
    status.filter(|status| !status.version.is_empty()).is_some_and(|status| match what {
        "files" => status.files == Some(on),
        _ => status.unattended == on,
    })
}

fn comes_true(so: impl Fn() -> bool, at_most: Duration) -> bool {
    let started = Instant::now();
    while !so() {
        if started.elapsed() > at_most {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    true
}

/// Takes the PC off its server. `status`: what the helper says now. `at_most`: how long
/// each of the two steps may take.
pub fn leave(folder: &Path, status: impl Fn() -> Option<Status>, at_most: Duration) -> Result<String, String> {
    leave_wish(folder, &serde_json::json!({ "leave": true }), at_most)?;
    if !comes_true(|| !status().is_some_and(|status| status.enrolled), at_most) {
        return Err("The service still says that this PC is added. Its log may say why.".into());
    }
    if status().is_some_and(|status| status.not_told) {
        return Ok(
            "This PC has forgotten its server, but the server could not be told. Remove its entry on the server's web page too.".into()
        );
    }
    Ok("This PC was removed from its server.".into())
}

/// Leaves a request for the helper, and waits until it has taken it.
fn leave_wish(folder: &Path, wish: &serde_json::Value, at_most: Duration) -> Result<(), String> {
    let file = folder.join("set.json");
    put(&file, &wish.to_string()).map_err(|e| format!("{}: {e} (run this as an administrator)", file.display()))?;
    let started = Instant::now();
    while started.elapsed() < at_most {
        if !file.exists() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(&file);
    Err("The service did not answer. Is someone's session, or the sign-in screen, on this PC's screen?".into())
}

/// What a change of direct connections left in the computer's folder before 0.11. One of them can hold the
/// record of a password.
const LEFT_BY_DIRECT: [&str; 4] = ["direct.json", "direct-answer.json", "direct.new", "direct-answer.new"];

fn drop_left_files(folder: &Path) {
    for name in LEFT_BY_DIRECT {
        match std::fs::remove_file(folder.join(name)) {
            Ok(()) => remvanta_engine::note(&format!("helper: {name} of direct connections is removed")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            // The next start tries it again.
            Err(error) => remvanta_engine::note(&format!("helper: {name} could not be removed: {error}")),
        }
    }
}

/// Keeps how the core stands. The version comes with it: until then nothing is known, and whoever reads the
/// status takes one without a version for that. A trial counts as running from there.
fn hear(status: &mut Status, event: &Event, version: &str) {
    let Event::State {
        server,
        organization,
        enrolled,
        device_id,
        device_name,
        verification_code,
        online,
        unattended,
        files,
        key_protection,
        asking,
        refused,
        ..
    } = event
    else {
        return;
    };
    *status = Status {
        version: version.into(),
        asking: asking.clone(),
        enrolled: *enrolled,
        device_id: device_id.filter(|_| *enrolled),
        removed: refused.clone(),
        not_told: status.not_told && !enrolled && asking.is_none(),
        name: device_name.clone(),
        server: server.clone(),
        organization: organization.clone(),
        online: *online,
        unattended: *unattended,
        files: Some(*files),
        verification_code: verification_code.clone(),
        key_protection: key_protection.clone(),
        ..std::mem::take(status)
    };
}

/// Runs the helper until its service is gone or the core stops. Gives the exit code.
pub fn run(config: Config, places: Places, seat: &dyn Seat) -> i32 {
    let folder = places.folder;
    let trial = config.trial;
    let (events, received) = mpsc::channel::<Event>();
    let engine = match Engine::start(config, move |event| drop(events.send(event)), None) {
        Ok(engine) => engine,
        Err(_) => return 1,
    };
    let _ = std::fs::remove_file(&places.busy);
    remvanta_engine::note("helper: started");
    // A version that is being tried leaves everything as it is. After the core's start, which opens the log.
    if !trial {
        drop_left_files(&folder);
    }
    // Set while an administrator's `service-join` waits for its answer.
    let mut joining: Option<Joining> = None;
    let mut before = Before::default();
    // Who is connected now, in the order they came: the banner names them.
    let mut connected: Vec<(Uuid, String)> = Vec::new();
    // Those of them that were told to end.
    let mut shut: Vec<Uuid> = Vec::new();
    // What the app on this PC is told, and the answers of the person who was asked.
    // Without a version until the core has said how it stands: whoever reads it knows then
    // that nothing is known yet.
    let refused =
        crate::trial::remembered(&folder.join("service")).filter(|tries| tries.tries > 0).map_or_else(String::new, |tries| tries.version);
    let mut status = Status { refused, ..Default::default() };
    let mut told = None;
    let (answers, answered) = mpsc::channel::<(Uuid, bool)>();
    let mut asked: Vec<(Uuid, Vec<String>)> = Vec::new();
    loop {
        if seat.gone() {
            remvanta_engine::note("helper: the service is gone, ending");
            return 0;
        }
        take_join(&folder, &engine, &mut joining, &mut before, &mut status);
        take_confirm(&folder, &engine);
        take_wish(&folder, &engine);
        tell_status(&places.status, &status, &mut told);
        while let Ok((session_id, approve)) = answered.try_recv() {
            if let Some(at) = asked.iter().position(|(id, _)| *id == session_id) {
                let (_, capabilities) = asked.remove(at);
                remvanta_engine::note(if approve { "helper: the person here said yes" } else { "helper: the person here did not say yes" });
                // A yes covers what the question named, nothing else.
                engine.send(Command::Decide {
                    session_id,
                    approve,
                    capabilities: if approve { super::asked_capabilities(&capabilities) } else { Vec::new() },
                });
            }
        }
        // A click on the banner is a person at this PC ending it. Without a banner nobody there could see or end it.
        // That ends a new session as soon as it is there, and each is told once.
        let clicked = seat.banner_clicked();
        let why = if clicked { "the banner was clicked" } else { "the banner cannot be shown on the desktop that is on screen" };
        shut.retain(|id| connected.iter().any(|(there, _)| there == id));
        if clicked || seat.banner_unseen() {
            let ends: Vec<Uuid> = connected.iter().map(|(id, _)| *id).filter(|id| clicked || !shut.contains(id)).collect();
            if !ends.is_empty() {
                remvanta_engine::note(&format!("helper: {why}, the sessions are ended"));
            }
            for session_id in ends {
                engine.send(Command::End { session_id });
                shut.push(session_id);
            }
        }
        let heard = received.recv_timeout(Duration::from_millis(200));
        if let Ok(event) = &heard {
            hear(&mut status, event, places.version);
        }
        match heard {
            Ok(Event::Session { session_id, role, state, peer_name, .. }) if role == "host" => {
                connected.retain(|(id, _)| *id != session_id);
                if state != "ended" {
                    connected.push((session_id, peer_name));
                }
                // The service puts no new version in place while this note is there.
                if connected.is_empty() {
                    let _ = std::fs::remove_file(&places.busy);
                } else {
                    let _ = std::fs::write(&places.busy, "");
                }
                let names: Vec<String> = connected.iter().map(|(_, name)| name.clone()).collect();
                seat.banner(super::banner_text(&names));
                status.connected = names;
            }
            // A request that needs a yes is put to a person signed in at their own desktop.
            // At the lock or sign-in screen nobody can be asked, and it is refused. A session
            // with nobody asked never becomes this event.
            Ok(Event::SessionRequested { session_id, user_name, controller_name, capabilities, .. }) => {
                if seat.own_desk() {
                    remvanta_engine::note("helper: a request that needs a yes is put to the person here");
                    asked.push((session_id, capabilities.clone()));
                    seat.ask(session_id, super::question_text(&user_name, &controller_name, &capabilities), answers.clone());
                } else {
                    remvanta_engine::note("helper: a request that needs a person was refused, nobody can be asked here");
                    engine.send(Command::Decide { session_id, approve: super::ANSWER_WHEN_ASKED, capabilities: Vec::new() });
                }
            }
            Ok(Event::State { enrolled, device_id, device_name, unattended, asking, .. }) => {
                // The core goes on with a request that another helper had out: whoever waits for it hears on.
                if let (None, Some(asking)) = (&joining, &asking) {
                    joining = Some(Joining {
                        since: Instant::now(),
                        was: device_id,
                        unattended,
                        asks: true,
                        request: asking.request.clone(),
                        told: false,
                        confirming: false,
                        problem: String::new(),
                    });
                }
                if let Some(now) = &mut joining {
                    let over = match &asking {
                        // Another request than the one it waits for: an older one, or a hand-over's.
                        Some(asking) if !now.asks || asking.request != now.request => false,
                        Some(asking) => {
                            if asking.confirm && !std::mem::replace(&mut now.confirming, true) {
                                answer_join(&folder, serde_json::json!({ "confirm": asking.code }));
                            } else if !asking.code.is_empty() && !std::mem::replace(&mut now.told, true) {
                                answer_join(&folder, serde_json::json!({ "code": asking.code }));
                            }
                            false
                        }
                        // Added, and the switch is as asked: only then a connection right after works.
                        None if added(now, device_id.filter(|_| enrolled), unattended) => {
                            answer_join(&folder, serde_json::json!({ "ok": true, "name": device_name }));
                            true
                        }
                        None if !now.problem.is_empty() => {
                            status.problem = now.problem.clone();
                            answer_join(&folder, serde_json::json!({ "ok": false, "error": now.problem }));
                            true
                        }
                        // Taken back.
                        None if now.asks && now.told => {
                            answer_join(&folder, serde_json::json!({ "ok": false, "error": "The PC was not added." }));
                            true
                        }
                        None => false,
                    };
                    if over {
                        joining = None;
                    }
                }
            }
            // About a session: it says nothing about the PC being added.
            Ok(Event::Error { session_id: Some(_), .. }) => {}
            Ok(Event::Error { code, message, .. }) => {
                if code == "SERVER_NOT_TOLD" {
                    status.not_told = true;
                }
                if code == "STORAGE" {
                    let _ = put(&folder.join(NOT_KEPT), &message);
                }
                if let Some(now) = &mut joining {
                    if now.asks {
                        // The state that follows tells whether that was the end of it.
                        now.problem = message;
                    } else {
                        joining = None;
                        answer_join(&folder, serde_json::json!({ "ok": false, "error": message }));
                    }
                }
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return 1,
        }
        if joining.as_ref().is_some_and(|j| j.since.elapsed() > if j.asks { ASKING_AT_MOST } else { Duration::from_secs(45) }) {
            joining = None;
            answer_join(&folder, serde_json::json!({ "ok": false, "error": "The server did not answer in time." }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testfolder::TestFolder;

    fn joining(was: Option<Uuid>, asks: bool, told: bool) -> Joining {
        Joining {
            since: Instant::now(),
            was,
            unattended: true,
            asks,
            request: String::new(),
            told,
            confirming: false,
            problem: String::new(),
        }
    }

    #[test]
    fn a_pc_that_was_added_before_is_added_only_as_another_computer() {
        let (old, new) = (Uuid::from_u128(1), Uuid::from_u128(2));
        assert!(added(&joining(None, true, true), Some(new), true));
        assert!(!added(&joining(None, true, true), None, true));
        assert!(!added(&joining(Some(old), true, true), Some(old), true), "it asks again and is the old one until the yes");
        assert!(added(&joining(Some(old), true, true), Some(new), true));
        // A line with a code: the core first says once more how it stood.
        assert!(!added(&joining(Some(old), false, false), Some(old), true));
        assert!(added(&joining(Some(old), false, false), Some(new), true));
        assert!(!added(&joining(None, false, false), Some(new), false), "the switch is not as asked yet");
    }

    fn state(online: bool) -> Event {
        Event::State {
            server: "https://r.example".into(),
            organization: "Home".into(),
            enrolled: true,
            device_id: Some(Uuid::from_u128(1)),
            device_name: "Den".into(),
            verification_code: String::new(),
            signed_in: false,
            user: serde_json::Value::Null,
            online,
            hosting: true,
            unattended: true,
            files: false,
            key_protection: "tpm".into(),
            log_file: String::new(),
            refused: String::new(),
            app_only: None,
            asking: None,
        }
    }

    #[test]
    fn a_service_that_is_tried_runs_once_its_core_has_said_how_it_stands() {
        let mut status = Status { refused: "0.9.0".into(), connected: vec!["Mona".into()], ..Status::default() };
        // As the service's loop reads it: a status without a version is none.
        let works = |status: &Status| super::super::works("0.11.0", true, true, Some(status).filter(|status| !status.version.is_empty()));
        assert!(!works(&status).running);
        hear(&mut status, &Event::Error { code: "OFFLINE".into(), message: "No.".into(), session_id: None }, "0.11.0");
        assert!(!works(&status).running, "an error says nothing of it");
        hear(&mut status, &state(false), "0.11.0");
        assert_eq!((status.version.as_str(), works(&status).running, works(&status).online), ("0.11.0", true, false));
        hear(&mut status, &state(true), "0.11.0");
        assert!(works(&status).online);
        assert_eq!((status.name.as_str(), status.files, status.device_id), ("Den", Some(false), Some(Uuid::from_u128(1))));
        assert_eq!((status.refused.as_str(), status.connected.len()), ("0.9.0", 1), "what the core does not say stays");
    }

    /// A seat whose service is gone: the helper starts and ends at once.
    struct Gone;

    impl Seat for Gone {
        fn banner(&self, _: Option<String>) {}
        fn banner_clicked(&self) -> bool {
            false
        }
        fn own_desk(&self) -> bool {
            false
        }
        fn ask(&self, _: Uuid, _: String, _: mpsc::Sender<(Uuid, bool)>) {}
        fn gone(&self) -> bool {
            true
        }
    }

    #[test]
    fn what_direct_connections_left_is_removed_and_nothing_else() {
        let folder = TestFolder::with_log("left");
        for name in LEFT_BY_DIRECT.iter().chain(&["identity.json", "set.json"]) {
            std::fs::write(folder.join(name), "{}").unwrap();
        }
        drop_left_files(&folder);
        drop_left_files(&folder);
        let mut there: Vec<_> = std::fs::read_dir(&folder).unwrap().map(|file| file.unwrap().file_name()).collect();
        there.sort();
        assert_eq!(there, ["identity.json", "set.json"]);
        std::fs::remove_dir_all(&folder).unwrap();

        // The log says what became of them, and a trial leaves them. This is one test with the part above: all
        // tests write to one log.
        use remvanta_engine::{AudioMode, ClipboardMode, InputMode};
        // A folder of that name cannot be removed as a file, on any system.
        std::fs::create_dir_all(folder.join("direct.json")).unwrap();
        std::fs::write(folder.join("direct-answer.json"), "{}").unwrap();
        let start = |trial| {
            let config = Config {
                state_dir: folder.to_path_buf(),
                platform: "linux".into(),
                os_version: "1".into(),
                app_version: "0.11.0".into(),
                computer_name: "Den".into(),
                can_host: false,
                input: InputMode::Off,
                clipboard: ClipboardMode::Off,
                files_dir: None,
                files_worker: None,
                test_pattern: true,
                fail_capture: false,
                audio: AudioMode::Off,
                audio_playout: false,
                audio_stats: false,
                update: None,
                hardware: None,
                trial,
            };
            let places =
                Places { folder: folder.to_path_buf(), busy: folder.join("busy"), status: folder.join("status.json"), version: "0.11.0" };
            assert_eq!(run(config, places, &Gone), 0);
            std::fs::read_to_string(folder.join("logs").join("remvanta.log")).unwrap()
        };
        // The installed one first: no log is open yet then, as in a helper that has just started.
        let log = start(false);
        assert!(log.contains("helper: direct.json could not be removed: "), "{log}");
        assert!(log.contains("helper: direct-answer.json of direct connections is removed"), "{log}");
        assert!(!folder.join("direct-answer.json").exists());
        std::fs::write(folder.join("direct-answer.json"), "{}").unwrap();
        let tried = start(true);
        assert!(!tried[log.len()..].contains("direct"), "{tried}");
        assert!(folder.join("direct-answer.json").exists());
    }

    #[test]
    fn a_wish_changes_what_it_names_and_nothing_else() {
        let wished = |value| wished(&value).into_iter().map(|(command, _)| command).collect::<Vec<_>>();
        assert!(matches!(wished(serde_json::json!({"unattended": false}))[..], [Command::SetUnattended { enabled: false }]));
        assert!(matches!(wished(serde_json::json!({"files": true}))[..], [Command::SetFiles { enabled: true }]));
        assert!(matches!(wished(serde_json::json!({"leave": true}))[..], [Command::Unenroll { quiet: false }]));
        for nothing in [serde_json::json!({"leave": false}), serde_json::json!({"leave": "true"}), serde_json::Value::Null] {
            assert!(wished(nothing).is_empty());
        }
    }

    #[test]
    fn a_pc_has_left_its_server_only_once_the_service_says_so() {
        let folder = TestFolder::new("leave");
        let wish = folder.join("set.json");
        let short = Duration::from_millis(300);
        assert!(set(&folder, "files", false, || true, short).unwrap_err().contains("did not answer"));
        assert!(leave(&folder, || None, short).unwrap_err().contains("did not answer"), "no helper took it");
        assert!(!wish.exists(), "and none takes it later");
        // A helper that takes the wish, as this one's loop does.
        let taking = |command: &dyn Fn() -> Result<String, String>| {
            let taken = std::thread::spawn({
                let wish = wish.clone();
                move || {
                    while std::fs::remove_file(&wish).is_err() {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            });
            let done = command();
            taken.join().unwrap();
            done
        };
        let long = Duration::from_secs(2);
        let said = |enrolled, not_told| move || Some(Status { enrolled, not_told, ..Status::default() });
        assert!(taking(&|| leave(&folder, said(false, false), long)).unwrap().contains("was removed from its server"));
        assert!(taking(&|| leave(&folder, said(false, true), long)).unwrap().contains("could not be told"));
        assert!(taking(&|| leave(&folder, said(true, false), long)).unwrap_err().contains("still says"));
        // A switch, too, is done only when the service says so: that the wish was taken is not enough.
        assert!(taking(&|| set(&folder, "unattended", false, || true, long)).unwrap().contains("Nobody connects"));
        assert!(taking(&|| set(&folder, "unattended", false, || false, long)).unwrap_err().contains("does not say"));
    }

    #[test]
    fn a_switch_is_as_the_status_of_a_service_that_has_spoken_says() {
        let said = Status { version: "0.11.0".into(), unattended: true, files: Some(false), ..Status::default() };
        assert!(stands(Some(&said), "unattended", true) && !stands(Some(&said), "unattended", false));
        assert!(stands(Some(&said), "files", false) && !stands(Some(&said), "files", true));
        assert!(!stands(None, "unattended", false));
        assert!(!stands(Some(&Status::default()), "unattended", false), "its helper has just started");
    }

    #[test]
    fn nobody_finds_half_a_file() {
        use std::io::Read;
        let folder = TestFolder::new("put");
        let file = folder.join("put.json");
        put(&file, "first").unwrap();
        // Whoever reads just now goes on with the whole of the old one.
        let mut reader = std::fs::File::open(&file).unwrap();
        put(&file, "second").unwrap();
        let mut text = String::new();
        reader.read_to_string(&mut text).unwrap();
        assert_eq!((text.as_str(), std::fs::read_to_string(&file).unwrap().as_str()), ("first", "second"));
        drop(reader);
    }

    #[test]
    fn the_key_of_a_hand_over_reaches_the_core() {
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let line = "http://r.example#AB";
        let given = join_request(line, None, true, &words(&["service-setup", line, "--server-key=Ab_1", "--ask"]));
        let Some(Command::Join { line: to, server_key, unattended, .. }) = join_command(&given, "m") else { panic!("{given}") };
        assert_eq!((to.as_str(), server_key.as_str(), unattended), (line, "Ab_1", false));
        // What an app before 0.11 leaves.
        let old = serde_json::json!({ "line": line, "name": "Den", "unattended": true });
        let Some(Command::Join { name, server_key, .. }) = join_command(&old, "m") else { panic!("{old}") };
        assert_eq!((name.as_str(), server_key.as_str()), ("Den", ""));
        let asks = join_request("https://r.example", Some("Den"), false, &words(&["service-join", "https://r.example"]));
        assert!(matches!(join_command(&asks, "m"), Some(Command::AskToJoin { request, .. }) if request == "m"));
        assert!(join_command(&serde_json::Value::Null, "m").is_none());
    }

    #[test]
    fn a_request_waits_until_it_is_known_whether_the_server_still_knows_the_pc() {
        let start = Instant::now();
        let said = Status { version: "0.11.0".into(), enrolled: true, ..Status::default() };
        let waits = |status: &Status| Before::default().waits(status, start);
        assert!(waits(&Status::default()), "the core has said nothing yet");
        assert!(waits(&said));
        assert!(!waits(&Status { online: true, ..said.clone() }), "it is told that it is added already");
        assert!(!waits(&Status { removed: "removed".into(), ..said.clone() }));
        assert!(!waits(&Status { enrolled: false, ..said.clone() }));
        let mut before = Before::default();
        assert!(before.waits(&said, start));
        assert!(before.waits(&said, start + Duration::from_secs(40)));
        assert!(!before.waits(&said, start + Before::AT_MOST), "and not for ever");
    }

    #[test]
    fn a_switch_that_could_not_be_saved_is_told() {
        let folder = TestFolder::new("not-kept");
        let helper = |why: Option<&'static str>| {
            let folder = folder.to_path_buf();
            std::thread::spawn(move || {
                while !folder.join("set.json").exists() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                if let Some(why) = why {
                    put(&folder.join(NOT_KEPT), why).unwrap();
                }
                std::fs::remove_file(folder.join("set.json")).unwrap();
            })
        };
        let at_most = Duration::from_secs(5);
        let there = helper(Some("The disk is full."));
        assert!(set(&folder, "unattended", false, || true, at_most).unwrap_err().contains("The disk is full."));
        there.join().unwrap();
        // The next one is judged by itself.
        let there = helper(None);
        assert!(set(&folder, "unattended", false, || true, at_most).is_ok());
        there.join().unwrap();
    }
}
