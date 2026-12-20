//! The app's own two switches, kept in `app.json` in its state folder. Both are on until
//! the person turns them off.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Look for a new version once a day and download it in the background.
    pub automatic_updates: bool,
    /// Start the app when the person signs in to this computer.
    pub start_with_computer: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { automatic_updates: true, start_with_computer: true }
    }
}

/// Reads the file's text. Anything missing or unreadable counts as "on".
pub fn parse(text: &str) -> Settings {
    let value: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let on = |name: &str| value.get(name).and_then(serde_json::Value::as_bool).unwrap_or(true);
    Settings { automatic_updates: on("automatic_updates"), start_with_computer: on("start_with_computer") }
}

pub fn text(settings: Settings) -> String {
    serde_json::json!({"automatic_updates": settings.automatic_updates, "start_with_computer": settings.start_with_computer}).to_string()
}

pub fn load(state_dir: &Path) -> Settings {
    std::fs::read_to_string(state_dir.join("app.json")).map(|text| parse(&text)).unwrap_or_default()
}

pub fn save(state_dir: &Path, settings: Settings) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(state_dir.join("app.json"), text(settings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_switches_are_on_until_turned_off() {
        assert_eq!(parse(""), Settings::default());
        assert_eq!(parse("not json"), Settings::default());
        assert_eq!(parse(r#"{"automatic_updates": "yes"}"#), Settings::default());
        assert!(Settings::default().automatic_updates && Settings::default().start_with_computer);
    }

    #[test]
    fn a_switch_turned_off_stays_off() {
        let off = Settings { automatic_updates: false, start_with_computer: true };
        assert_eq!(parse(&text(off)), off);
        assert_eq!(parse(r#"{"start_with_computer": false}"#), Settings { automatic_updates: true, start_with_computer: false });
    }
}
