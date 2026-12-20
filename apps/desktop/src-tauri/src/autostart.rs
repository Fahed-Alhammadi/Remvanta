//! Starting with the computer: once this computer is added to a server, the app registers
//! itself to start when its user signs in, so the computer can be reached again after a
//! restart without anyone opening the app. It starts with `--background`: no window.
//!
//! Linux: an entry in the user's autostart folder (the XDG autostart specification).
//! Windows: a value under the user's own Run key, only for an installed copy.
//! A development build registers nothing: the place is shared with an installed Remvanta.

/// One argument of an `Exec` line. A plain path stays as it is; anything else is put in
/// double quotes with the four characters the specification names escaped. A backslash is
/// doubled once more, because the whole value is a string of the desktop file.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // tested on every system, used on one
pub fn exec_argument(program: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+:@,".contains(c);
    if !program.is_empty() && program.chars().all(plain) {
        return program.to_owned();
    }
    let mut out = String::from("\"");
    for c in program.chars() {
        match c {
            '"' | '`' | '$' => {
                out.push('\\');
                out.push(c);
            }
            '\\' => out.push_str("\\\\\\\\"),
            '%' => out.push_str("%%"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of the autostart entry.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // tested on every system, used on one
pub fn entry(name: &str, program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment=Remote desktop for your own computers\nExec={} --background\nIcon=io.remvanta.desktop\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exec_argument(program)
    )
}

/// The value under the Run key on Windows.
#[cfg_attr(not(windows), allow(dead_code))] // tested on every system, used on one
pub fn windows_run_value(program: &str) -> String {
    format!("\"{program}\" --background")
}

#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "macos", allow(dead_code))] // a Mac asks its system instead
pub enum Change {
    Write,
    Remove,
    Nothing,
}

/// What to do with the entry: `existing` is what is there now, `text` what should be.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn change(wanted: bool, existing: Option<&str>, text: &str) -> Change {
    match (wanted, existing) {
        (true, Some(now)) if now == text => Change::Nothing,
        (true, _) => Change::Write,
        (false, Some(_)) => Change::Remove,
        (false, None) => Change::Nothing,
    }
}

/// Whether this copy of the app can register itself at all. When not, its switch is not shown.
pub fn supported() -> bool {
    system::supported()
}

/// Registers the app to start with the computer, or takes that back. `wanted` is the
/// person's own switch; nothing is registered before this computer is added to a server.
pub fn apply(enrolled: bool, wanted: bool) {
    if let Err(error) = system::apply(enrolled && wanted) {
        eprintln!("remvanta: starting with the computer could not be set: {error}");
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::path::PathBuf;

    use super::{Change, change, entry};
    use crate::{hooks, paths};

    /// A development build registers itself only when a test asks, and under its own name.
    fn file() -> Option<PathBuf> {
        let name = match (paths::DEV, hooks::dev_option("AUTOSTART_TEST").as_deref()) {
            (false, _) => "remvanta.desktop",
            (true, Some("1")) => "remvanta-dev.desktop",
            (true, _) => return None,
        };
        let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
        };
        Some(config.join("autostart").join(name))
    }

    pub fn supported() -> bool {
        file().is_some()
    }

    pub fn apply(wanted: bool) -> std::io::Result<()> {
        let Some(file) = file() else { return Ok(()) };
        // An AppImage is started through its own file, which stays the same across updates.
        let program = match std::env::var_os("APPIMAGE").filter(|v| !v.is_empty()) {
            Some(image) => PathBuf::from(image),
            None => std::env::current_exe()?,
        };
        let text = entry(paths::app_name(paths::DEV), &program.to_string_lossy());
        let existing = std::fs::read_to_string(&file).ok();
        match change(wanted, existing.as_deref(), &text) {
            Change::Write => {
                if let Some(folder) = file.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                std::fs::write(&file, text)
            }
            Change::Remove => std::fs::remove_file(&file),
            Change::Nothing => Ok(()),
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{Change, change, windows_run_value};
    use crate::paths;

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Remvanta";

    /// Only an installed copy registers itself: the installer puts `uninstall.exe` next to
    /// the program. A portable copy or a development build may be gone tomorrow.
    fn installed() -> bool {
        let program = std::env::current_exe().unwrap_or_default();
        !paths::DEV && program.parent().is_some_and(|folder| folder.join("uninstall.exe").exists())
    }

    pub fn supported() -> bool {
        installed()
    }

    pub fn apply(wanted: bool) -> std::io::Result<()> {
        let program = std::env::current_exe()?;
        if !installed() {
            return Ok(());
        }
        fn other(error: impl std::fmt::Display) -> std::io::Error {
            std::io::Error::other(error.to_string())
        }
        let key = windows_registry::CURRENT_USER.create(RUN).map_err(other)?;
        let text = windows_run_value(&program.to_string_lossy());
        let existing = key.get_string(NAME).ok();
        match change(wanted, existing.as_deref(), &text) {
            Change::Write => key.set_string(NAME, &text).map_err(other),
            Change::Remove => key.remove_value(NAME).map_err(other),
            Change::Nothing => Ok(()),
        }
    }
}

// On a Mac the system starts the app at sign-in, as a login item of the app's own bundle.
// A development build never registers and never removes anything: the entry belongs to
// the installed app.
#[cfg(target_os = "macos")]
mod system {
    use crate::paths;

    pub fn supported() -> bool {
        let program = std::env::current_exe().unwrap_or_default();
        !paths::DEV && program.to_string_lossy().contains(".app/Contents/MacOS/")
    }

    pub fn apply(wanted: bool) -> std::io::Result<()> {
        if !supported() {
            return Ok(());
        }
        crate::mac::login_item(wanted)
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod system {
    pub fn supported() -> bool {
        false
    }

    pub fn apply(_wanted: bool) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_needs_no_quotes() {
        assert_eq!(exec_argument("/usr/bin/remvanta"), "/usr/bin/remvanta");
        assert_eq!(exec_argument("/opt/Remvanta-0.4.0_x86.AppImage"), "/opt/Remvanta-0.4.0_x86.AppImage");
    }

    #[test]
    fn a_path_with_a_space_or_a_special_character_is_quoted_and_escaped() {
        assert_eq!(exec_argument("/home/a b/Remvanta.AppImage"), r#""/home/a b/Remvanta.AppImage""#);
        assert_eq!(exec_argument(r#"/home/a"b/r"#), r#""/home/a\"b/r""#);
        assert_eq!(exec_argument("/home/$x/`r`"), r#""/home/\$x/\`r\`""#);
        assert_eq!(exec_argument(r"/home/a\b/r"), r#""/home/a\\\\b/r""#);
        assert_eq!(exec_argument("/home/100%/r"), r#""/home/100%%/r""#, "a percent sign is a field code unless doubled");
    }

    #[test]
    fn the_entry_starts_the_app_in_the_background() {
        let text = entry("Remvanta", "/usr/bin/remvanta");
        assert!(text.starts_with("[Desktop Entry]\nType=Application\nName=Remvanta\n"), "{text}");
        assert!(text.contains("\nExec=/usr/bin/remvanta --background\n"), "{text}");
        assert!(text.contains("\nTerminal=false\n") && text.ends_with('\n'), "{text}");
    }

    #[test]
    fn the_windows_value_quotes_the_program() {
        assert_eq!(
            windows_run_value(r"C:\Users\A B\AppData\Local\Remvanta\remvanta.exe"),
            r#""C:\Users\A B\AppData\Local\Remvanta\remvanta.exe" --background"#
        );
    }

    #[test]
    fn the_entry_is_written_only_when_it_differs_and_removed_only_when_it_is_there() {
        assert_eq!(change(true, None, "x"), Change::Write);
        assert_eq!(change(true, Some("old"), "x"), Change::Write);
        assert_eq!(change(true, Some("x"), "x"), Change::Nothing);
        assert_eq!(change(false, Some("x"), "x"), Change::Remove);
        assert_eq!(change(false, None, "x"), Change::Nothing);
    }
}
