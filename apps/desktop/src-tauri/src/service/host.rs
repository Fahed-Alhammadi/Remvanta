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
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    if let Some(enabled) = value["unattended"].as_bool() {
        remvanta_engine::note(if enabled {
            "helper: an administrator turned on connections with nobody here"
        } else {
            "helper: an administrator turned off connections with nobody here"
        });
        engine.send(Command::SetUnattended { enabled });
    }
    let _ = std::fs::remove_file(&wish);
}

/// Writes what the app may read, in one step, so a reader never finds half a file.
pub fn write_status(file: &Path, status: &Status) -> bool {
    let draft = file.with_extension("new");
    std::fs::write(&draft, serde_json::to_vec(status).unwrap_or_default()).is_ok() && std::fs::rename(&draft, file).is_ok()
}

fn tell_status(file: &Path, status: &Status, told: &mut Option<Status>) {
    if told.as_ref() != Some(status) && write_status(file, status) {
        *told = Some(status.clone());
    }
}

fn take_join(folder: &Path, engine: &Engine, waiting: &mut Option<(Instant, bool)>) {
    let request = folder.join("join.json");
    let Ok(text) = std::fs::read_to_string(&request) else { return };
    let _ = std::fs::remove_file(&request);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let (Some(line), name) = (value["line"].as_str(), value["name"].as_str().unwrap_or_default()) else { return };
    let unattended = value["unattended"].as_bool().unwrap_or(true);
    engine.send(Command::Join { line: line.into(), name: name.into(), unattended });
    *waiting = Some((Instant::now(), unattended));
}

fn answer_join(folder: &Path, value: serde_json::Value) {
    let _ = std::fs::write(folder.join("join-result.json"), value.to_string());
}

/// Adds the computer to a server. The helper does it, not the administrator's command:
/// the computer's key belongs to the service's account. `ask`: the PC is added with
/// "connect when nobody is here" off.
pub fn join(folder: &Path, line: &str, name: Option<&str>, ask: bool) -> Result<String, String> {
    let (request, answer) = (folder.join("join.json"), folder.join("join-result.json"));
    let _ = std::fs::remove_file(&answer);
    let text = serde_json::json!({ "line": line, "name": name.unwrap_or_default(), "unattended": !ask }).to_string();
    std::fs::write(&request, text).map_err(|e| format!("{}: {e} (run this as an administrator)", request.display()))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(text) = std::fs::read_to_string(&answer) {
            let _ = std::fs::remove_file(&answer);
            let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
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

/// The administrator's switch for "connect when nobody is here". The helper holds the
/// PC's identity, so the wish is left for it, as with adding the PC.
pub fn set_unattended(folder: &Path, on: bool) -> Result<String, String> {
    let wish = folder.join("set.json");
    std::fs::write(&wish, serde_json::json!({ "unattended": on }).to_string())
        .map_err(|e| format!("{}: {e} (run this as an administrator)", wish.display()))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        if !wish.exists() {
            return Ok(if on {
                "People in this PC's group can connect when nobody is here.".into()
            } else {
                "Nobody connects to this PC without a yes from a person signed in here.".into()
            });
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = std::fs::remove_file(&wish);
    Err("The service did not answer.".into())
}

/// Runs the helper until its service is gone or the core stops. Gives the exit code.
pub fn run(config: Config, places: Places, seat: &dyn Seat) -> i32 {
    let folder = places.folder;
    let (events, received) = mpsc::channel::<Event>();
    let engine = match Engine::start(config, move |event| drop(events.send(event)), None) {
        Ok(engine) => engine,
        Err(_) => return 1,
    };
    let _ = std::fs::remove_file(&places.busy);
    remvanta_engine::note("helper: started");
    // Set while an administrator's `service-join` waits for its answer: since when, and
    // how "connect when nobody is here" was asked to be.
    let mut joining: Option<(Instant, bool)> = None;
    // The same for an administrator's change of direct connections.
    let mut wishes = super::direct::Wishes::default();
    // Who is connected now, in the order they came: the banner names them.
    let mut connected: Vec<(Uuid, String)> = Vec::new();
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
        take_join(&folder, &engine, &mut joining);
        take_wish(&folder, &engine);
        wishes.take(&folder, &engine);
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
        // A click on the banner is a person at this PC ending it.
        if seat.banner_clicked() {
            remvanta_engine::note("helper: the banner was clicked, the sessions are ended");
            for (session_id, _) in &connected {
                engine.send(Command::End { session_id: *session_id });
            }
        }
        let heard = received.recv_timeout(Duration::from_millis(200));
        if let Ok(event) = &heard {
            wishes.hear(&folder, event);
            if let Some(direct) = super::direct::DirectStatus::from(event) {
                status.direct = Some(direct);
                // It always follows the first state, so now both are known.
                status.version = places.version.into();
            }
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
            Ok(Event::State {
                server, organization, enrolled, device_name, verification_code, online, unattended, key_protection, ..
            }) => {
                // Added, and the switch is as asked: only then a connection right after works.
                if joining.is_some_and(|(_, wanted)| enrolled && unattended == wanted) {
                    joining = None;
                    answer_join(&folder, serde_json::json!({ "ok": true, "name": device_name }));
                }
                status = Status {
                    enrolled,
                    name: device_name,
                    server,
                    organization,
                    online,
                    unattended,
                    verification_code,
                    key_protection,
                    ..status
                };
            }
            Ok(Event::Error { message, .. }) if joining.is_some() => {
                joining = None;
                answer_join(&folder, serde_json::json!({ "ok": false, "error": message }));
            }
            Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return 1,
        }
        if joining.is_some_and(|(since, _)| since.elapsed() > Duration::from_secs(45)) {
            joining = None;
            answer_join(&folder, serde_json::json!({ "ok": false, "error": "The server did not answer in time." }));
        }
    }
}
