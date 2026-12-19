//! Input events: what a controller may send, and where a host applies them.
//!
//! The shapes are the control channel's contract (`contracts/control.md`). Positions are
//! fractions of the shared screen, so neither side needs to know the other's resolution.

use std::{fs::OpenOptions, io::Write, path::PathBuf};

use serde::{Deserialize, Serialize};

pub use crate::capture::Display;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum InputEvent {
    /// The pointer moved. x and y run from 0 to 1 across the shared screen.
    Move {
        x: f64,
        y: f64,
    },
    Button {
        button: Button,
        down: bool,
        x: f64,
        y: f64,
    },
    /// Scroll, in lines. Positive dy goes towards the top of the document, as turning a
    /// wheel away from you does. Positive dx goes towards its left edge.
    Scroll {
        dx: f64,
        dy: f64,
    },
    /// A physical key, named as in the W3C "code" values (KeyA, Enter, ShiftLeft).
    Key {
        code: String,
        down: bool,
    },
    /// Let go of every key and button. Sent when the viewer loses focus.
    Release,
}

impl InputEvent {
    /// Refuses values no honest controller sends.
    pub fn is_valid(&self) -> bool {
        let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        match self {
            InputEvent::Move { x, y } | InputEvent::Button { x, y, .. } => unit(*x) && unit(*y),
            InputEvent::Scroll { dx, dy } => dx.is_finite() && dy.is_finite() && dx.abs() <= 100.0 && dy.abs() <= 100.0,
            InputEvent::Key { code, .. } => !code.is_empty() && code.len() <= 32 && code.bytes().all(|b| b.is_ascii_alphanumeric()),
            InputEvent::Release => true,
        }
    }

    /// Pointer moves may be dropped when the network is slow; nothing else may.
    pub fn droppable(&self) -> bool {
        matches!(self, InputEvent::Move { .. })
    }
}

/// What a controller asks about the host's screens, on the control channel. A session
/// that may only watch may ask too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScreenRequest {
    /// Which screens are there?
    Displays,
    /// Share this one from now on.
    Display { id: String },
}

/// The host's answer to either request: its screens, in the system's order, and the one it
/// shares now. The list is empty on a host that cannot offer a choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case", deny_unknown_fields)]
pub enum ScreenNotice {
    Displays { displays: Vec<Display>, current: String },
}

/// The most screens a list may have, and the longest name in it.
pub const MAX_DISPLAYS: usize = 16;
pub const MAX_DISPLAY_NAME: usize = 64;

impl ScreenNotice {
    /// Refuses a list no honest host sends.
    pub fn is_valid(&self) -> bool {
        let ScreenNotice::Displays { displays, current } = self;
        let id = |id: &str| !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit());
        displays.len() <= MAX_DISPLAYS
            && displays.iter().all(|d| id(&d.id) && d.name.chars().count() <= MAX_DISPLAY_NAME && !d.name.chars().any(char::is_control))
            && (displays.is_empty() && current.is_empty() || displays.iter().any(|d| d.id == *current))
    }
}

/// Where a host puts the input it accepts.
pub trait InputSink: Send {
    fn apply(&mut self, event: &InputEvent);
    /// Lets go of everything that is held down. Called on focus loss, disconnect and end.
    fn release_all(&mut self);
}

#[derive(Debug, Clone, Default)]
pub enum InputMode {
    /// This device never accepts input.
    #[default]
    Off,
    /// Apply input to this computer (needs the system's permission).
    System,
    /// Write each accepted event to a file, one JSON object per line. For tests.
    Log(PathBuf),
}

pub fn sink(mode: &InputMode) -> Option<Box<dyn InputSink>> {
    match mode {
        InputMode::Off => None,
        InputMode::Log(path) => Some(Box::new(LogSink { path: path.clone() })),
        InputMode::System => crate::input::system_sink(),
    }
}

struct LogSink {
    path: PathBuf,
}

impl LogSink {
    fn line(&self, text: &str) {
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = writeln!(file, "{text}");
        }
    }
}

impl InputSink for LogSink {
    fn apply(&mut self, event: &InputEvent) {
        self.line(&serde_json::to_string(event).unwrap_or_default());
    }
    fn release_all(&mut self) {
        self.line(r#"{"t":"release_all"}"#);
    }
}

/// True when this computer will let the app control it.
pub fn system_input_allowed() -> bool {
    #[cfg(target_os = "macos")]
    return crate::macos::accessibility_allowed();
    #[cfg(target_os = "linux")]
    return crate::linux::control_allowed();
    #[cfg(windows)]
    return true;
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    false
}

fn system_sink() -> Option<Box<dyn InputSink>> {
    #[cfg(target_os = "macos")]
    return system_input_allowed().then(|| Box::new(crate::macos::SystemInput::default()) as Box<dyn InputSink>);
    #[cfg(target_os = "linux")]
    return crate::linux::SystemInput::new().map(|sink| Box::new(sink) as Box<dyn InputSink>);
    #[cfg(windows)]
    return Some(Box::new(crate::windows::SystemInput::default()));
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_messages_have_the_contracts_shape() {
        assert_eq!(serde_json::from_str::<ScreenRequest>(r#"{"t":"displays"}"#).unwrap(), ScreenRequest::Displays);
        assert_eq!(
            serde_json::from_str::<ScreenRequest>(r#"{"t":"display","id":"229"}"#).unwrap(),
            ScreenRequest::Display { id: "229".into() }
        );
        assert!(serde_json::from_str::<ScreenRequest>(r#"{"t":"display","id":"229","more":1}"#).is_err());
        // Input is not mistaken for a question about screens, nor the other way round.
        assert!(serde_json::from_str::<ScreenRequest>(r#"{"t":"release"}"#).is_err());
        assert!(serde_json::from_str::<InputEvent>(r#"{"t":"displays"}"#).is_err());

        let notice = |text: &str| serde_json::from_str::<ScreenNotice>(text).map(|n| n.is_valid()).unwrap_or(false);
        assert!(notice(r#"{"t":"displays","displays":[{"id":"228","name":"DUMMY0"},{"id":"229","name":""}],"current":"229"}"#));
        assert!(notice(r#"{"t":"displays","displays":[],"current":""}"#));
        // The shared screen must be one of the list, ids are numbers, names are short and plain.
        assert!(!notice(r#"{"t":"displays","displays":[{"id":"228","name":""}],"current":"7"}"#));
        assert!(!notice(r#"{"t":"displays","displays":[{"id":"two","name":""}],"current":"two"}"#));
        assert!(!notice(r#"{"t":"displays","displays":[{"id":"1","name":"a\nb"}],"current":"1"}"#));
        assert!(!notice(&format!(r#"{{"t":"displays","displays":[{{"id":"1","name":"{}"}}],"current":"1"}}"#, "n".repeat(65))));
        let many: Vec<String> = (0..17).map(|n| format!(r#"{{"id":"{n}","name":""}}"#)).collect();
        assert!(!notice(&format!(r#"{{"t":"displays","displays":[{}],"current":"0"}}"#, many.join(","))));
    }

    #[test]
    fn events_have_the_contracts_shape() {
        let e: InputEvent = serde_json::from_str(r#"{"t":"button","button":"left","down":true,"x":0.5,"y":0.25}"#).unwrap();
        assert_eq!(e, InputEvent::Button { button: Button::Left, down: true, x: 0.5, y: 0.25 });
        assert_eq!(serde_json::to_string(&InputEvent::Move { x: 0.0, y: 1.0 }).unwrap(), r#"{"t":"move","x":0.0,"y":1.0}"#);
        assert!(serde_json::from_str::<InputEvent>(r#"{"t":"move","x":0.1,"y":0.1,"extra":1}"#).is_err());
        assert!(serde_json::from_str::<InputEvent>(r#"{"t":"shell","command":"rm"}"#).is_err());
    }

    #[test]
    fn values_out_of_range_are_refused() {
        assert!(InputEvent::Move { x: 0.5, y: 0.5 }.is_valid());
        assert!(!InputEvent::Move { x: 1.5, y: 0.5 }.is_valid());
        assert!(!InputEvent::Move { x: f64::NAN, y: 0.5 }.is_valid());
        assert!(!InputEvent::Scroll { dx: 0.0, dy: 1e9 }.is_valid());
        assert!(InputEvent::Key { code: "KeyA".into(), down: true }.is_valid());
        assert!(!InputEvent::Key { code: "../etc".into(), down: true }.is_valid());
        assert!(!InputEvent::Key { code: String::new(), down: true }.is_valid());
    }
}
