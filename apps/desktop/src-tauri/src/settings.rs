//! The app's own switches, kept in `app.json` in its state folder. The first two are on
//! until the person turns them off; the third follows this computer's use until they choose.

use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Look for a new version once a day and download it in the background.
    pub automatic_updates: bool,
    /// Start the app when the person signs in to this computer.
    pub start_with_computer: bool,
    /// Install a downloaded version without asking. `None`: the person has not chosen.
    pub install_updates_alone: Option<bool>,
}

impl Settings {
    /// Whether a downloaded version is installed without asking. Until the person chooses,
    /// that is so on a computer others may use when nobody is there: nobody sits at it to
    /// press "Restart to update". A computer someone works on waits for them.
    pub fn installs_alone(&self, unattended: bool) -> bool {
        self.install_updates_alone.unwrap_or(unattended)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings { automatic_updates: true, start_with_computer: true, install_updates_alone: None }
    }
}

/// Reads the file's text. Anything missing or unreadable counts as "on".
pub fn parse(text: &str) -> Settings {
    let value: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    let on = |name: &str| value.get(name).and_then(serde_json::Value::as_bool).unwrap_or(true);
    Settings {
        automatic_updates: on("automatic_updates"),
        start_with_computer: on("start_with_computer"),
        install_updates_alone: value.get("install_updates_alone").and_then(serde_json::Value::as_bool),
    }
}

pub fn text(settings: Settings) -> String {
    let mut value =
        serde_json::json!({"automatic_updates": settings.automatic_updates, "start_with_computer": settings.start_with_computer});
    if let Some(chosen) = settings.install_updates_alone {
        value["install_updates_alone"] = chosen.into();
    }
    value.to_string()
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
        let off = Settings { automatic_updates: false, ..Settings::default() };
        assert_eq!(parse(&text(off)), off);
        assert_eq!(parse(r#"{"start_with_computer": false}"#), Settings { start_with_computer: false, ..Settings::default() });
    }

    #[test]
    fn installing_alone_follows_the_unattended_switch_until_the_person_chooses() {
        let untouched = parse("");
        assert_eq!(untouched.install_updates_alone, None);
        assert!(untouched.installs_alone(true), "a computer nobody sits at");
        assert!(!untouched.installs_alone(false), "a computer someone works on");
        let off = parse(r#"{"install_updates_alone": false}"#);
        assert!(!off.installs_alone(true), "the person said no");
        let on = parse(r#"{"install_updates_alone": true}"#);
        assert!(on.installs_alone(false), "the person said yes");
    }

    #[test]
    fn the_choice_about_installing_alone_is_kept_and_no_choice_stays_no_choice() {
        let chosen = Settings { install_updates_alone: Some(false), ..Settings::default() };
        assert_eq!(parse(&text(chosen)), chosen);
        assert_eq!(parse(&text(Settings::default())).install_updates_alone, None);
    }
}
