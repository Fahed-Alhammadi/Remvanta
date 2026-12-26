//! Direct connections of a PC the system service shares. The service keeps them, so what
//! the app shows is read from the service's status, and each change is made by an
//! administrator's program, line by line: at a terminal, or for an app that hands its own
//! PC over. An administrator's yes to anything else is good for that one thing.
//!
//! A line is one of the core's commands (docs/core-interface.md); the answer is
//! `{"ok": true, "event": ...}` or `{"ok": false, "error": "..."}`. The words go through the
//! program's own input and output on Linux and a private pipe on Windows: a password is
//! never on a command line or in a file.
#![cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]

use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use remvanta_engine::{Command, Engine, Event};
use serde_json::{Value, json};

use super::Word;

/// The file a change is left in for the service's helper, and the one it answers in. Both
/// are in the folder only administrators and the system may open.
const WISH: &str = "direct.json";
const ANSWER: &str = "direct-answer.json";

/// Said when the other end is gone without an answer.
pub const STOPPED: &str = "The administrator's program stopped.";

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
        let answer = self.hear().ok_or(STOPPED)?;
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
        "direct_host" | "direct_discoverable" | "direct_port" | "direct_forget" | "direct_key" | "direct_take" | "state" => {
            Ok(line.clone())
        }
        _ => Err("That is not a setting of direct connections.".into()),
    }
}

/// The administrator's side at a terminal: does what is typed until that ends.
pub fn serve(folder: &Path, talk: &mut Talk) {
    while let Some(line) = talk.hear() {
        if talk.say(&change(folder, &line)).is_err() {
            return;
        }
    }
}

/// One change, and what came of it.
pub fn change(folder: &Path, line: &Value) -> Value {
    // Turned on, or taken over: other computers must get through this PC's firewall too.
    if line["cmd"] == "direct_take" || (line["cmd"] == "direct_host" && line["enabled"] == true) {
        super::let_others_in();
    }
    wish(line).and_then(|wish| carry_out(folder, &wish)).unwrap_or_else(|error| json!({ "ok": false, "error": error }))
}

/// The administrator's side for a program that waits at the other end. That one has no rights of its own, and
/// the administrator said yes to `word` and to nothing else: the word is carried out, answered, and that is all.
/// Only an app that hands its own PC over goes on, with its direct connections. Gives the exit code.
pub fn attend(word: Word, talk: &mut Talk, carry: impl FnOnce(Word) -> Result<String, String>, change: impl Fn(&Value) -> Value) -> i32 {
    let hands_over = match &word {
        Word::Setup { server: Some(server), .. } | Word::Join { server, .. } => super::hands_over(server),
        _ => false,
    };
    let done = match word {
        Word::Direct => Err("Direct connections of the service are changed by an administrator in a terminal.".into()),
        word => carry(word),
    };
    let fine = done.is_ok();
    let _ = talk.say(&match done {
        Ok(_) => json!({ "ok": true, "event": null }),
        Err(error) => json!({ "ok": false, "error": error }),
    });
    if fine && hands_over {
        for step in ["direct_key", "direct_take"] {
            let Some(line) = talk.hear() else { break };
            let fits = line["cmd"] == step;
            let answer = if fits { change(&line) } else { json!({ "ok": false, "error": "That is not a part of handing this PC over." }) };
            if talk.say(&answer).is_err() || !fits {
                break;
            }
        }
    }
    i32::from(!fine)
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

/// The helper's side of one change at a time. The core does what it is sent in order, so
/// what it says between a change and the mark sent right after it is what came of the change.
#[derive(Default)]
pub struct Wishes {
    waiting: Option<Waiting>,
}

struct Waiting {
    mark: String,
    /// The change asks for the service's key: nothing else is an answer.
    key: bool,
    said: Option<Value>,
    failed: Option<String>,
}

/// What can go wrong with direct connections; other errors of the core belong to something else.
const ERRORS: [&str; 8] =
    ["PASSWORD_NEEDED", "NOT_POSSIBLE", "PASSWORD_NOT_SET", "STORAGE", "NO_KEY", "NOT_GIVEN", "NOT_TAKEN", "UNKNOWN_COMMAND"];

impl Wishes {
    /// Takes a change an administrator left, once.
    pub fn take(&mut self, folder: &Path, engine: &Engine) {
        let request = folder.join(WISH);
        let Ok(text) = std::fs::read_to_string(&request) else { return };
        let _ = std::fs::remove_file(&request);
        match serde_json::from_str::<Command>(&text) {
            Ok(command) => {
                remvanta_engine::note("helper: an administrator changed direct connections");
                engine.send(command.clone());
                engine.send(Command::DirectMark { id: self.wait_for(&command) });
            }
            Err(_) => leave(folder, &json!({ "ok": false, "error": "The service does not know that setting." })),
        }
    }

    fn wait_for(&mut self, command: &Command) -> String {
        let mark = remvanta_engine::Uuid::new_v4().to_string();
        let key = matches!(command, Command::DirectKey);
        self.waiting = Some(Waiting { mark: mark.clone(), key, said: None, failed: None });
        mark
    }

    /// The core said something. Leaves the answer once the change is done.
    pub fn hear(&mut self, folder: &Path, event: &Event) {
        if let Some(answer) = self.answer(event) {
            leave(folder, &answer);
        }
    }

    fn answer(&mut self, event: &Event) -> Option<Value> {
        let waiting = self.waiting.as_mut()?;
        match event {
            Event::DirectKey { .. } if waiting.key => waiting.said = Some(json!(event)),
            Event::Direct { .. } if !waiting.key => waiting.said = Some(json!(event)),
            Event::Error { code, message, session_id: None } if ERRORS.contains(&code.as_str()) => waiting.failed = Some(message.clone()),
            Event::DirectMarked { id } if *id == waiting.mark => {
                let done = self.waiting.take()?;
                return Some(match (done.failed, done.said) {
                    (Some(error), _) => json!({ "ok": false, "error": error }),
                    (None, Some(event)) => json!({ "ok": true, "event": event }),
                    (None, None) => json!({ "ok": false, "error": "The service did not say what came of it." }),
                });
            }
            _ => {}
        }
        None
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
    /// Others on the network may find it. A service from before does not say, and cannot change it.
    #[serde(default)]
    pub discoverable: Option<bool>,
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
        let Event::Direct { enabled, has_password, port, discoverable, listening, problem, addresses, callers, .. } = event else {
            return None;
        };
        Some(DirectStatus {
            enabled: *enabled,
            has_password: *has_password,
            port: *port,
            discoverable: Some(*discoverable),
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

    /// What an administrator's program carried out for these lines, and how often it answered.
    fn attended(word: Word, lines: &[&str]) -> (Vec<String>, Vec<bool>) {
        #[derive(Clone, Default)]
        struct Said(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
        impl Write for Said {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let lines: String = lines.iter().map(|cmd| format!("{}\n", json!({ "cmd": cmd }))).collect();
        let (said, done) = (Said::default(), std::cell::RefCell::new(Vec::new()));
        let mut talk = Talk { says: Box::new(said.clone()), ..talk(&lines) };
        let carry = |_| {
            done.borrow_mut().push("word".to_owned());
            Ok(String::new())
        };
        attend(word, &mut talk, carry, |line| {
            done.borrow_mut().push(line["cmd"].as_str().unwrap_or_default().to_owned());
            json!({ "ok": true, "event": null })
        });
        let said = String::from_utf8(said.0.take()).unwrap();
        let answers = said.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["ok"] == true).collect();
        (done.into_inner(), answers)
    }

    #[test]
    fn an_administrators_yes_is_good_for_one_thing() {
        let more = ["direct_password", "direct_host", "direct_key", "direct_take"];
        let asks = || "https://r.example".to_owned();
        for word in [
            Word::Files(false),
            Word::Unattended(false),
            Word::Leave,
            Word::Install,
            Word::Uninstall,
            Word::Setup { server: None, name: None },
            Word::Setup { server: Some(asks()), name: None },
            Word::Join { server: asks(), name: None },
        ] {
            let what = format!("{word:?}");
            assert_eq!(attended(word, &more), (vec!["word".to_owned()], vec![true]), "{what}");
        }
        assert_eq!(attended(Word::Direct, &more), (vec![], vec![false]), "only at a terminal");
    }

    #[test]
    fn a_hand_over_moves_the_direct_connections_and_no_more() {
        let with_code = || Word::Setup { server: Some("https://r.example#AB".into()), name: None };
        let done = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let whole = (done(&["word", "direct_key", "direct_take"]), vec![true; 3]);
        assert_eq!(attended(with_code(), &["direct_key", "direct_take"]), whole);
        assert_eq!(attended(with_code(), &["direct_key", "direct_take", "direct_take", "direct_host"]), whole);
        assert_eq!(attended(with_code(), &[]), (done(&["word"]), vec![true]), "the app had none");
        for other in ["direct_password", "direct_host", "direct_port", "direct_forget", "direct_discoverable", "state", ""] {
            assert_eq!(attended(with_code(), &[other, "direct_key"]), (done(&["word"]), vec![true, false]), "{other}");
            let second = (done(&["word", "direct_key"]), vec![true, true, false]);
            assert_eq!(attended(with_code(), &["direct_key", other, "direct_take"]), second, "{other}");
        }
        let join = Word::Join { server: "https://r.example#AB".into(), name: None };
        assert_eq!(attended(join, &["direct_key", "direct_take"]), whole);
    }

    #[test]
    fn a_word_that_failed_is_answered_and_takes_nothing_more() {
        let word = Word::Setup { server: Some("https://r.example#AB".into()), name: None };
        let mut talk = talk("{\"cmd\":\"direct_key\"}\n");
        let code = attend(word, &mut talk, |_| Err("no".into()), |_| panic!("nothing was set up"));
        assert_eq!(code, 1);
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
        assert!(wish(&json!({"cmd": "direct_discoverable", "enabled": false})).is_ok());
        assert!(wish(&json!({"cmd": "direct_search"})).is_err(), "the service only shows itself");
        assert_eq!(wish(&json!({"cmd": "direct_port", "port": 5000})).unwrap()["port"], 5000);
    }

    fn stands(enabled: bool) -> Event {
        Event::Direct {
            possible: String::new(),
            enabled,
            has_password: true,
            port: 47820,
            discoverable: true,
            listening: enabled,
            problem: String::new(),
            addresses: Vec::new(),
            callers: Vec::new(),
            saved: Vec::new(),
            recent: Vec::new(),
        }
    }

    #[test]
    fn what_the_core_says_at_its_start_is_not_the_answer() {
        // The change was left before the helper ran: the core's first words come in between.
        let mut wishes = Wishes::default();
        let id = wishes.wait_for(&Command::DirectKey);
        assert!(wishes.answer(&stands(false)).is_none());
        assert!(wishes.answer(&Event::DirectMarked { id: "another".into() }).is_none());
        assert!(wishes.answer(&Event::DirectKey { public_key: "abc".into() }).is_none(), "only once it is done");
        let answer = wishes.answer(&Event::DirectMarked { id }).unwrap();
        assert_eq!((answer["ok"].as_bool(), answer["event"]["public_key"].as_str()), (Some(true), Some("abc")));

        // For a change the last word counts, not the first.
        let id = wishes.wait_for(&Command::DirectHost { enabled: true });
        assert!(wishes.answer(&stands(false)).is_none());
        assert!(wishes.answer(&stands(true)).is_none());
        assert_eq!(wishes.answer(&Event::DirectMarked { id }).unwrap()["event"]["enabled"], true);
    }

    #[test]
    fn a_change_that_failed_is_told_and_another_things_error_is_not_its_own() {
        let mut wishes = Wishes::default();
        let error = |code: &str| Event::Error { code: code.into(), message: "No.".into(), session_id: None };
        let id = wishes.wait_for(&Command::DirectHost { enabled: true });
        assert!(wishes.answer(&error("OFFLINE")).is_none());
        assert!(wishes.answer(&stands(true)).is_none());
        assert_eq!(wishes.answer(&Event::DirectMarked { id }).unwrap()["ok"], true);
        let id = wishes.wait_for(&Command::DirectHost { enabled: true });
        assert!(wishes.answer(&error("PASSWORD_NEEDED")).is_none());
        assert!(wishes.answer(&stands(false)).is_none());
        assert_eq!(wishes.answer(&Event::DirectMarked { id }).unwrap()["error"], "No.");
        let id = wishes.wait_for(&Command::DirectKey);
        assert_eq!(wishes.answer(&Event::DirectMarked { id }).unwrap()["ok"], false, "no key is not a yes");
    }

    #[test]
    fn an_answer_is_what_came_of_it() {
        assert_eq!(talk("{\"ok\":true,\"event\":{\"event\":\"direct_key\"}}\n").answer().unwrap()["event"], "direct_key");
        assert_eq!(talk("{\"ok\":false,\"error\":\"no\"}\n").answer(), Err("no".into()));
        assert_eq!(talk("").answer(), Err(STOPPED.into()));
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
            on_server: None,
        };
        let recent =
            remvanta_engine::Recent { at: 5, name: "Laptop".into(), address: "192.168.1.9".into(), seconds: 1, result: "connected".into() };
        let event = Event::Direct {
            possible: String::new(),
            enabled: true,
            has_password: true,
            port: 47820,
            discoverable: true,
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
