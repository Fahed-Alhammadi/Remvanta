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
    if let Some(enabled) = value["files"].as_bool() {
        remvanta_engine::note(if enabled {
            "helper: an administrator turned on files"
        } else {
            "helper: an administrator turned off files"
        });
        engine.send(Command::SetFiles { enabled });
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

/// An administrator's `service-join` that waits for its answer.
struct Joining {
    since: Instant,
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

/// Longer than a server keeps a request: the core's own answer comes first.
const ASKING_AT_MOST: Duration = Duration::from_secs(17 * 60);

fn start_join(engine: &Engine, value: &serde_json::Value) -> Option<Joining> {
    // Before the pasted line went, the word for it was "line". An older command may still say so.
    let server = value["server"].as_str().or_else(|| value["line"].as_str())?.to_owned();
    let name = value["name"].as_str().unwrap_or_default().to_owned();
    let unattended = value["unattended"].as_bool().unwrap_or(true);
    let asks = !server.contains('#');
    // Before the PC can be reached at all.
    if value["files"] == false {
        engine.send(Command::SetFiles { enabled: false });
    }
    let request = Uuid::new_v4().simple().to_string();
    if asks {
        engine.send(Command::AskToJoin { server, name, unattended, request: request.clone() });
    } else {
        engine.send(Command::Join { line: server, name, unattended });
    }
    Some(Joining { since: Instant::now(), unattended, asks, request, told: false, confirming: false, problem: String::new() })
}

fn take_join(folder: &Path, engine: &Engine, waiting: &mut Option<Joining>) {
    let request = folder.join("join.json");
    let Ok(text) = std::fs::read_to_string(&request) else { return };
    let _ = std::fs::remove_file(&request);
    if let Some(joining) = start_join(engine, &serde_json::from_str(&text).unwrap_or_default()) {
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
    // In one step: the command that waits must not find half an answer.
    let (draft, answer) = (folder.join("join-result.new"), folder.join("join-result.json"));
    let _ = std::fs::write(&draft, value.to_string()).and_then(|()| std::fs::rename(&draft, &answer));
}

const NO_HTTPS: &str = "Without https this PC is added by an administrator in a terminal, who compares the code: remvanta service-join and the server's address.";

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
    // Nobody could be asked for the last word there: say so before anything is sent.
    if !wait && !server.contains('#') && server.trim_start().to_ascii_lowercase().starts_with("http://") {
        return Err(NO_HTTPS.into());
    }
    let (request, answer) = (folder.join("join.json"), folder.join("join-result.json"));
    let _ = std::fs::remove_file(&answer);
    let _ = std::fs::remove_file(folder.join("confirm.json"));
    // "line" is what the service up to 0.10 reads: it can still be the one that runs.
    let text = serde_json::json!({ "server": server, "line": server, "name": name.unwrap_or_default(), "unattended": !ask,
        "files": !std::env::args().any(|word| word == super::NO_FILES) })
    .to_string();
    std::fs::write(&request, text).map_err(|e| format!("{}: {e} (run this as an administrator)", request.display()))?;
    let mut until = Instant::now() + Duration::from_secs(60);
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
                    return Err(NO_HTTPS.into());
                }
                let word = same(code);
                let said = serde_json::json!({ "same": matches!(word, Ok(true)), "code": code }).to_string();
                std::fs::write(folder.join("confirm.json"), said).map_err(|e| e.to_string())?;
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
/// helper holds the PC's identity, so the wish is left for it, as with adding the PC.
pub fn set(folder: &Path, what: &str, on: bool) -> Result<String, String> {
    let wish = folder.join("set.json");
    std::fs::write(&wish, serde_json::json!({ what: on }).to_string())
        .map_err(|e| format!("{}: {e} (run this as an administrator)", wish.display()))?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(15) {
        if !wish.exists() {
            return Ok(match (what, on) {
                ("files", true) => "Whoever connects can use the files of the person signed in here.",
                ("files", false) => "Nobody who connects can use files on this PC.",
                (_, true) => "People in this PC's group can connect when nobody is here.",
                (_, false) => "Nobody connects to this PC without a yes from a person signed in here.",
            }
            .into());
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
    // Set while an administrator's `service-join` waits for its answer.
    let mut joining: Option<Joining> = None;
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
        if folder.join("join.json").exists() {
            status.problem = String::new();
        }
        take_join(&folder, &engine, &mut joining);
        take_confirm(&folder, &engine);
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
                server,
                organization,
                enrolled,
                device_name,
                verification_code,
                online,
                unattended,
                files,
                key_protection,
                asking,
                ..
            }) => {
                // The core goes on with a request that another helper had out: whoever waits for it hears on.
                if let (None, Some(asking)) = (&joining, &asking) {
                    joining = Some(Joining {
                        since: Instant::now(),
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
                        None if enrolled && if now.asks { now.told } else { unattended == now.unattended } => {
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
                status = Status {
                    asking,
                    enrolled,
                    name: device_name,
                    server,
                    organization,
                    online,
                    unattended,
                    files: Some(files),
                    verification_code,
                    key_protection,
                    ..status
                };
            }
            // About a session: it says nothing about the PC being added.
            Ok(Event::Error { session_id: Some(_), .. }) => {}
            Ok(Event::Error { message, .. }) => {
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
