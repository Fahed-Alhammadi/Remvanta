//! The clipboard: plain text only, at most 64 KiB, and only when a person asks for it.
//! Nothing is copied by itself and nothing is kept.

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use serde::{Deserialize, Serialize};

/// The most text one transfer carries, in bytes of UTF-8.
pub const MAX_TEXT: usize = 64 * 1024;
/// The most one message on the clipboard channel may be. Text of the allowed size fits
/// unless it is mostly control characters, which JSON writes six times as long.
pub const MAX_MESSAGE: usize = 200_000;

#[derive(Debug, Clone, Default)]
pub enum ClipboardMode {
    /// This device never passes its clipboard.
    #[default]
    Off,
    /// The computer's own clipboard.
    System,
    /// A file stands in for the clipboard. For tests, so they never touch the real one.
    File(PathBuf),
}

/// What travels on the `clipboard` data channel, see `contracts/control.md`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Message {
    /// Controller to host: put this text on your clipboard.
    Set { text: String },
    /// Controller to host: send me the text on your clipboard.
    Get,
    /// Host to controller: the answer to `get`.
    Text { text: String },
    /// Host to controller: `set` was done.
    Ok { bytes: usize },
    /// Host to controller: `not_text`, `too_large`, `busy` or `failed`.
    Error { code: String },
}

/// Lets the program close the system's clipboard for a while: asked before each read and
/// write. The Windows service closes it while the lock or sign-in screen is shown.
pub fn set_gate(open: impl Fn() -> bool + Send + Sync + 'static) {
    *GATE.write().expect("clipboard gate") = Some(Box::new(open));
}

type Gate = Box<dyn Fn() -> bool + Send + Sync>;
static GATE: std::sync::RwLock<Option<Gate>> = std::sync::RwLock::new(None);

fn shut() -> bool {
    GATE.read().expect("clipboard gate").as_ref().is_some_and(|open| !open())
}

fn system<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>) -> Result<T, arboard::Error> {
    // On X11 the text lives in the program that copied it, so that one clipboard object
    // has to stay alive. Elsewhere the system keeps the text and an object per use will do.
    #[cfg(target_os = "linux")]
    {
        static KEPT: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut kept = KEPT.lock().expect("clipboard");
        if kept.is_none() {
            *kept = Some(arboard::Clipboard::new()?);
        }
        f(kept.as_mut().expect("just set"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        f(&mut arboard::Clipboard::new()?)
    }
}

/// The text on the clipboard, or `None` when it is empty or holds something that is not text.
pub fn read(mode: &ClipboardMode) -> Result<Option<String>> {
    let text = match mode {
        ClipboardMode::Off => return Err(anyhow!("the clipboard is off on this device")),
        ClipboardMode::System if shut() => return Err(anyhow!("the clipboard is not available now")),
        ClipboardMode::System => match system(|c| c.get_text()) {
            Ok(text) => text,
            Err(arboard::Error::ContentNotAvailable) => return Ok(None),
            Err(error) => return Err(anyhow!("clipboard: {error}")),
        },
        ClipboardMode::File(path) => match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        },
    };
    Ok((!text.is_empty()).then_some(text))
}

pub fn write(mode: &ClipboardMode, text: &str) -> Result<()> {
    match mode {
        ClipboardMode::Off => Err(anyhow!("the clipboard is off on this device")),
        ClipboardMode::System if shut() => Err(anyhow!("the clipboard is not available now")),
        ClipboardMode::System => system(|c| c.set_text(text.to_owned())).map_err(|error| anyhow!("clipboard: {error}")),
        ClipboardMode::File(path) => Ok(std::fs::write(path, text)?),
    }
}

/// A message ready to send, or the reason it cannot be: `too_large`.
pub fn encode(message: &Message) -> Result<String, &'static str> {
    if let Message::Set { text } | Message::Text { text } = message
        && text.len() > MAX_TEXT
    {
        return Err("too_large");
    }
    match serde_json::to_string(message) {
        Ok(json) if json.len() <= MAX_MESSAGE => Ok(json),
        _ => Err("too_large"),
    }
}

/// A received message, if it is one and within the limits.
pub fn decode(data: &[u8]) -> Option<Message> {
    if data.len() > MAX_MESSAGE {
        return None;
    }
    let message: Message = serde_json::from_slice(data).ok()?;
    match &message {
        Message::Set { text } | Message::Text { text } if text.len() > MAX_TEXT || text.is_empty() => None,
        Message::Error { code } if code.len() > 32 => None,
        _ => Some(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_systems_clipboard_is_closed_while_the_program_says_so() {
        // As the Windows service does while the lock or sign-in screen is shown: the
        // clipboard of the person who locked the PC is not for whoever connects then.
        set_gate(|| false);
        let read = read(&ClipboardMode::System);
        let written = write(&ClipboardMode::System, "x");
        set_gate(|| true);
        assert!(read.is_err_and(|error| error.to_string().contains("not available now")));
        assert!(written.is_err_and(|error| error.to_string().contains("not available now")));
    }

    #[test]
    fn limits() {
        let fits = "a".repeat(MAX_TEXT);
        assert!(encode(&Message::Set { text: fits.clone() }).is_ok());
        assert_eq!(encode(&Message::Set { text: format!("{fits}a") }), Err("too_large"));
        // Allowed by its own size, but too long once written as JSON.
        assert_eq!(encode(&Message::Text { text: "\u{1}".repeat(MAX_TEXT) }), Err("too_large"));
        let sent = encode(&Message::Set { text: "héllo \"x\"\n".into() }).unwrap();
        assert_eq!(decode(sent.as_bytes()), Some(Message::Set { text: "héllo \"x\"\n".into() }));
        assert_eq!(decode(br#"{"t":"get"}"#), Some(Message::Get));
        assert_eq!(decode(br#"{"t":"set","text":""}"#), None);
        assert_eq!(decode(br#"{"t":"paste","text":"x"}"#), None);
        assert_eq!(decode(format!(r#"{{"t":"set","text":"{}"}}"#, "a".repeat(MAX_TEXT + 1)).as_bytes()), None);
    }

    #[test]
    fn a_file_stands_in_for_the_clipboard() {
        let path = std::env::temp_dir().join(format!("remvanta-clip-{}", std::process::id()));
        let mode = ClipboardMode::File(path.clone());
        assert_eq!(read(&mode).unwrap(), None);
        write(&mode, "one two").unwrap();
        assert_eq!(read(&mode).unwrap().as_deref(), Some("one two"));
        std::fs::remove_file(path).unwrap();
        assert!(read(&ClipboardMode::Off).is_err());
    }
}
