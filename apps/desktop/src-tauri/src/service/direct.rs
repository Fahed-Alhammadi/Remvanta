//! Direct connections of a PC the system service shares. The service keeps them, so what
//! the app shows is read from the service's status, and each change is made by an
//! administrator's program that the app talks to, line by line.
//!
//! A line from the app is one of the core's commands (docs/core-interface.md); the answer is
//! `{"ok": true, "event": ...}` or `{"ok": false, "error": "..."}`. The words go through the
//! program's own input and output on Linux and a private pipe on Windows: a password is
//! never on a command line or in a file.
#![cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]

use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use remvanta_engine::{Command, Engine, Event};
use serde_json::{Value, json};

/// The file a change is left in for the service's helper, and the one it answers in. Both
/// are in the folder only administrators and the system may open.
const WISH: &str = "direct.json";
const ANSWER: &str = "direct-answer.json";

/// The two ends of the talk between the app and the administrator's program.
pub struct Talk {
    pub hears: Box<dyn BufRead>,
    pub says: Box<dyn Write>,
}

impl Talk {
    pub fn say(&mut self, value: &Value) -> Result<(), String> {
        writeln!(self.says, "{value}").and_then(|()| self.says.flush()).map_err(|e| e.to_string())
    }

    /// The next line, or None when the other side is gone.
    pub fn hear(&mut self) -> Option<Value> {
        let mut line = String::new();
        // One line is far below this; more is not from the app.
        let mut limited = std::io::Read::take(&mut self.hears, 1 << 20);
        match limited.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap_or(Value::Null)),
        }
    }

    /// The app's side: one change, and what came of it.
    pub fn ask(&mut self, command: &Value) -> Result<Value, String> {
        self.say(command)?;
        self.answer()
    }

    pub fn answer(&mut self) -> Result<Value, String> {
        let answer = self.hear().ok_or("The administrator's program stopped.")?;
        if answer["ok"] == true { Ok(answer["event"].clone()) } else { Err(answer["error"].as_str().unwrap_or("It did not work.").into()) }
    }
}

/// What the administrator's program leaves for the helper. A password becomes its record
/// here and goes no further. Only what concerns direct connections is passed on.
pub fn wish(line: &Value) -> Result<Value, String> {
    match line["cmd"].as_str().unwrap_or_default() {
        "direct_password" => {
            let file = remvanta_engine::make_password(line["password"].as_str().unwrap_or_default())
                .map_err(|e| format!("The password was not set: {e:#}."))?;
            Ok(json!({ "cmd": "direct_password_file", "file": file, "forget": line["forget"] == true }))
        }
        "direct_host" | "direct_port" | "direct_forget" | "direct_key" | "direct_take" | "state" => Ok(line.clone()),
        _ => Err("That is not a setting of direct connections.".into()),
    }
}

/// The administrator's side: does what the app says until it is gone.
pub fn serve(folder: &Path, talk: &mut Talk) {
    while let Some(line) = talk.hear() {
        let answer = wish(&line).and_then(|wish| carry_out(folder, &wish)).unwrap_or_else(|error| json!({ "ok": false, "error": error }));
        if talk.say(&answer).is_err() {
            return;
        }
    }
}

/// Leaves a change for the helper and waits for its answer.
fn carry_out(folder: &Path, wish: &Value) -> Result<Value, String> {
    let (request, answer) = (folder.join(WISH), folder.join(ANSWER));
    let _ = std::fs::remove_file(&answer);
    let draft = folder.join("direct.new");
    std::fs::write(&draft, wish.to_string())
        .and_then(|()| std::fs::rename(&draft, &request))
        .map_err(|e| format!("{}: {e} (run this as an administrator)", request.display()))?;
    let started = Instant::now();
    // Right after the setup the helper is still on its way.
    while started.elapsed() < Duration::from_secs(45) {
        if let Some(value) = std::fs::read_to_string(&answer).ok().and_then(|text| serde_json::from_str(&text).ok()) {
            let _ = std::fs::remove_file(&answer);
            return Ok(value);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = std::fs::remove_file(&request);
    Err("The service did not answer. Is someone's session, or the sign-in screen, on this PC's screen?".into())
}

/// The helper's side of one change at a time.
#[derive(Default)]
pub struct Wishes {
    waiting: Option<Instant>,
}

impl Wishes {
    /// Takes a change an administrator left, once.
    pub fn take(&mut self, folder: &Path, engine: &Engine) {
        let request = folder.join(WISH);
        let Ok(text) = std::fs::read_to_string(&request) else { return };
        let _ = std::fs::remove_file(&request);
        match serde_json::from_str::<Command>(&text) {
            Ok(command) => {
                remvanta_engine::note("helper: an administrator changed direct connections");
                self.waiting = Some(Instant::now());
                engine.send(command);
            }
            Err(_) => leave(folder, &json!({ "ok": false, "error": "The service does not know that setting." })),
        }
    }

    /// The core said something: is it the answer?
    pub fn hear(&mut self, folder: &Path, event: &Event) {
        if self.waiting.is_none_or(|since| since.elapsed() > Duration::from_secs(40)) {
            return;
        }
        let answer = match event {
            Event::Direct { .. } | Event::DirectKey { .. } => json!({ "ok": true, "event": event }),
            Event::Error { message, session_id: None, .. } => json!({ "ok": false, "error": message }),
            _ => return,
        };
        self.waiting = None;
        leave(folder, &answer);
    }
}

fn leave(folder: &Path, answer: &Value) {
    let draft = folder.join("direct-answer.new");
    let _ = std::fs::write(&draft, answer.to_string()).and_then(|()| std::fs::rename(&draft, folder.join(ANSWER)));
}

/// What the service says about direct connections to the app of any user of the PC: names
/// and times, no address of another computer and no list of connections.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct DirectStatus {
    pub enabled: bool,
    pub has_password: bool,
    pub port: u16,
    pub listening: bool,
    pub problem: String,
    pub addresses: Vec<String>,
    pub callers: Vec<Used>,
}

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Used {
    pub device_id: String,
    pub name: String,
    pub platform: String,
    pub last_used: u64,
}

impl DirectStatus {
    pub fn from(event: &Event) -> Option<DirectStatus> {
        let Event::Direct { enabled, has_password, port, listening, problem, addresses, callers, .. } = event else { return None };
        Some(DirectStatus {
            enabled: *enabled,
            has_password: *has_password,
            port: *port,
            listening: *listening,
            problem: problem.clone(),
            addresses: addresses.clone(),
            callers: callers
                .iter()
                .map(|c| Used {
                    device_id: c.device_id.to_string(),
                    name: c.name.clone(),
                    platform: c.platform.clone(),
                    last_used: c.last_used,
                })
                .collect(),
        })
    }
}

/// The name of the private pipe on an administrator's command line. Only what this app makes.
pub fn talk_name(arguments: &[String]) -> Option<String> {
    let name = arguments.iter().find_map(|argument| argument.strip_prefix("--talk="))?;
    (name == "-" || (name.len() == 32 && name.chars().all(|c| c.is_ascii_hexdigit()))).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(said: &str) -> Talk {
        Talk { hears: Box::new(std::io::Cursor::new(said.as_bytes().to_vec())), says: Box::new(std::io::sink()) }
    }

    #[test]
    fn a_password_goes_no_further_than_the_administrators_program() {
        let left = wish(&json!({"cmd": "direct_password", "password": "meadow-lamp-river", "forget": true})).unwrap();
        assert_eq!((left["cmd"].as_str(), left["forget"].as_bool()), (Some("direct_password_file"), Some(true)));
        assert!(!left.to_string().contains("meadow"));
        assert!(serde_json::from_value::<Command>(left).is_ok(), "the core knows it");
        assert!(wish(&json!({"cmd": "direct_password", "password": "short"})).is_err());
    }

    #[test]
    fn only_direct_connections_can_be_changed_this_way() {
        for other in ["set_unattended", "join", "unenroll", "direct_give", "direct_connect", "shutdown", ""] {
            assert!(wish(&json!({ "cmd": other })).is_err(), "{other}");
        }
        assert_eq!(wish(&json!({"cmd": "direct_port", "port": 5000})).unwrap()["port"], 5000);
    }

    #[test]
    fn an_answer_is_what_came_of_it() {
        assert_eq!(talk("{\"ok\":true,\"event\":{\"event\":\"direct_key\"}}\n").answer().unwrap()["event"], "direct_key");
        assert_eq!(talk("{\"ok\":false,\"error\":\"no\"}\n").answer(), Err("no".into()));
        assert!(talk("").answer().is_err());
        assert!(talk("nonsense\n").answer().is_err());
    }

    #[test]
    fn the_status_holds_names_and_times_only() {
        let known = remvanta_engine::Known {
            device_id: remvanta_engine::Uuid::nil(),
            name: "Laptop".into(),
            platform: "macos".into(),
            address: "192.168.1.9".into(),
            last_used: 5,
            system: String::new(),
        };
        let recent =
            remvanta_engine::Recent { at: 5, name: "Laptop".into(), address: "192.168.1.9".into(), seconds: 1, result: "connected".into() };
        let event = Event::Direct {
            possible: String::new(),
            enabled: true,
            has_password: true,
            port: 47820,
            listening: true,
            problem: String::new(),
            addresses: vec!["192.168.1.20".into()],
            callers: vec![known.clone()],
            saved: vec![known],
            recent: vec![recent],
        };
        let text = serde_json::to_string(&DirectStatus::from(&event).unwrap()).unwrap();
        assert!(text.contains("Laptop") && !text.contains("192.168.1.9"), "{text}");
    }

    #[test]
    fn a_pipe_has_a_name_this_app_could_have_made() {
        let name = |text: &str| talk_name(&["service-setup".into(), format!("--talk={text}")]);
        assert!(name("0123456789abcdef0123456789abcdef").is_some());
        assert!(name("-").is_some());
        for bad in ["", "abc", "..\\..\\0123456789abcdef0123456789", "0123456789abcdef0123456789abcdeg"] {
            assert!(name(bad).is_none(), "{bad}");
        }
        assert!(talk_name(&["service-setup".into()]).is_none());
    }
}
