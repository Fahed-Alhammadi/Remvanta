//! Input events: what a controller may send, and where a host applies them.
//!
//! The shapes are the control channel's contract (`contracts/control.md`). Positions are
//! fractions of the shared screen, so neither side needs to know the other's resolution.

use std::{fs::OpenOptions, io::Write, path::PathBuf};

use serde::{Deserialize, Serialize};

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
