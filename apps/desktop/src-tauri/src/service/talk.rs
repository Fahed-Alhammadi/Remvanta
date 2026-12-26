//! How the app and the program an administrator started for it speak: through that program's own input
//! and output on Linux, and a private pipe on Windows. An administrator's yes is good for one word: it is
//! carried out and answered with `{"ok": true, "event": null}` or `{"ok": false, "error": "..."}`, and that
//! is all.
#![cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use super::Word;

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

    /// The app's side: what came of the word.
    pub fn answer(&mut self) -> Result<Value, String> {
        let answer = self.hear().ok_or(STOPPED)?;
        if answer["ok"] == true { Ok(answer["event"].clone()) } else { Err(answer["error"].as_str().unwrap_or("It did not work.").into()) }
    }
}

/// The administrator's side for a program that waits at the other end. That one has no rights of its own, and
/// the administrator said yes to `word` and to nothing else: whatever else it sends is not read. Gives the exit code.
pub fn attend(word: Word, talk: &mut Talk, carry: impl FnOnce(Word) -> Result<String, String>) -> i32 {
    let done = carry(word);
    let _ = talk.say(&match &done {
        Ok(_) => json!({ "ok": true, "event": null }),
        Err(error) => json!({ "ok": false, "error": error }),
    });
    i32::from(done.is_err())
}

/// The name of the private pipe on an administrator's command line. Only what this app makes.
pub fn talk_name(arguments: &[String]) -> Option<String> {
    let name = arguments.iter().find_map(|argument| argument.strip_prefix("--talk="))?;
    (name == "-" || (name.len() == 32 && name.chars().all(|c| c.is_ascii_hexdigit()))).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The other end sent these lines. What is said to it ends up in the second.
    fn talk(heard: &str) -> (Talk, std::rc::Rc<std::cell::RefCell<Vec<u8>>>) {
        struct Said(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);
        impl Write for Said {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.borrow_mut().write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let said = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        (Talk { hears: Box::new(std::io::Cursor::new(heard.as_bytes().to_vec())), says: Box::new(Said(said.clone())) }, said)
    }

    /// The exit code for a word, and everything that was answered.
    fn attended(word: Word, lines: &str, carry: impl FnOnce(Word) -> Result<String, String>) -> (i32, Vec<Value>) {
        let (mut talk, said) = talk(lines);
        let code = attend(word, &mut talk, carry);
        // What an older app goes on to send is still there: nobody has read it.
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut talk.hears, &mut rest).unwrap();
        assert_eq!(rest, lines);
        let said = String::from_utf8(said.take()).unwrap();
        (code, said.lines().map(|line| serde_json::from_str(line).unwrap()).collect())
    }

    #[test]
    fn an_administrators_yes_is_good_for_one_thing() {
        let more = "{\"cmd\":\"direct_key\"}\n{\"cmd\":\"direct_take\"}\n{\"cmd\":\"direct_password\"}\n";
        let asks = || "https://r.example".to_owned();
        let with_code = || "https://r.example#AB".to_owned();
        for word in [
            Word::Files(false),
            Word::Unattended(false),
            Word::Leave,
            Word::Install,
            Word::Uninstall,
            Word::Setup { server: None, name: None },
            Word::Setup { server: Some(asks()), name: None },
            Word::Setup { server: Some(with_code()), name: None },
            Word::Join { server: asks(), name: None },
            Word::Join { server: with_code(), name: None },
        ] {
            let what = format!("{word:?}");
            let done = attended(word, more, |word| {
                assert_eq!(format!("{word:?}"), what);
                Ok("This is for a terminal.".into())
            });
            assert_eq!(done, (0, vec![json!({ "ok": true, "event": null })]), "{what}");
        }
    }

    #[test]
    fn a_word_that_failed_is_answered_with_the_reason() {
        let done = attended(Word::Direct, "{\"cmd\":\"state\"}\n", |_| Err(super::super::DIRECT_GONE.into()));
        assert_eq!(done, (1, vec![json!({ "ok": false, "error": super::super::DIRECT_GONE })]));
    }

    #[test]
    fn an_answer_is_what_came_of_it() {
        let answer = |line: &str| talk(line).0.answer();
        assert_eq!(answer("{\"ok\":true,\"event\":{\"event\":\"state\"}}\n").unwrap()["event"], "state");
        assert_eq!(answer("{\"ok\":false,\"error\":\"no\"}\n"), Err("no".into()));
        assert_eq!(answer(""), Err(STOPPED.into()));
        assert!(answer("nonsense\n").is_err());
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
