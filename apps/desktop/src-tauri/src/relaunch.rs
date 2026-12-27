//! Starting the app again after an update, on a Mac.
//!
//! Tauri's own restart opens the new copy while the old one still runs. The Dock then gives it an icon of its own beside
//! the one the person keeps there, until the app is closed and opened again. So a small shell waits until this process
//! has ended, and only then opens the app. No arguments go along: the note of `updater::leave_note` says what to show.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

/// How the installed version is opened. `quiet`: it does not come to the front.
fn open_command(bundle: &Path, quiet: bool) -> Command {
    let mut open = Command::new("/usr/bin/open");
    if quiet {
        open.arg("-g");
    }
    open.arg(bundle);
    open
}

/// It gets the process number, then the program and its arguments, as arguments: nothing is put into the script's text.
/// It waits at most 30 seconds. The system may need a moment to notice that the old copy is gone, so the command is tried
/// up to ten times: without that the app would stay closed, and this Mac out of reach.
const WAIT_THEN_RUN: &str = r#"id=$1; shift; n=0; while kill -0 "$id" 2>/dev/null && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done; n=0; until "$@"; do n=$((n+1)); [ $n -ge 10 ] && exit 1; sleep 0.5; done"#;

/// Runs `command` once the process `id` has ended. Returns at once: the shell outlives this process.
fn start_after(id: u32, command: &Command) -> std::io::Result<()> {
    Command::new("/bin/sh")
        .args(["-c", WAIT_THEN_RUN, "sh", &id.to_string()])
        .arg(command.get_program())
        .args(command.get_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

/// Opens this app again as soon as it has ended. False when it does not run from an app, or the shell could not start.
#[cfg(target_os = "macos")]
pub fn once_ended(quiet: bool) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    crate::mac::bundle_of(&program).is_some_and(|bundle| start_after(std::process::id(), &open_command(bundle, quiet)).is_ok())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for(what: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while !what() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        what()
    }

    #[test]
    fn the_new_version_starts_only_when_the_old_one_has_ended() {
        // A name with a space and quotes: it is an argument, never a part of the script.
        let started = std::env::temp_dir().join(format!("remvanta started 'here' \"{}\"", std::process::id()));
        let _ = std::fs::remove_file(&started);
        let mut old = Command::new("sleep").arg("30").spawn().unwrap();
        let mut new = Command::new("touch");
        new.arg(&started);
        start_after(old.id(), &new).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        assert!(!started.exists(), "the old one still runs");
        old.kill().unwrap();
        old.wait().unwrap();
        assert!(wait_for(|| started.exists()), "started once it had ended");
        std::fs::remove_file(&started).unwrap();
    }

    #[test]
    fn a_start_that_fails_is_tried_again() {
        let tried = std::env::temp_dir().join(format!("remvanta-tried-{}", std::process::id()));
        let _ = std::fs::remove_file(&tried);
        let mut old = Command::new("true").spawn().unwrap();
        let id = old.id();
        old.wait().unwrap();
        let mut new = Command::new("/bin/sh");
        new.args(["-c", r#"echo x >> "$0"; [ $(wc -l < "$0") -ge 2 ]"#]).arg(&tried);
        start_after(id, &new).unwrap();
        assert!(wait_for(|| std::fs::read_to_string(&tried).is_ok_and(|text| text == "x\nx\n")));
        std::fs::remove_file(&tried).unwrap();
    }

    #[test]
    fn it_is_never_opened_as_a_second_copy() {
        let arguments =
            |quiet| open_command(Path::new("/Applications/Remvanta.app"), quiet).get_args().map(|a| a.to_owned()).collect::<Vec<_>>();
        assert_eq!(arguments(false), ["/Applications/Remvanta.app"]);
        assert_eq!(arguments(true), ["-g", "/Applications/Remvanta.app"]);
    }
}
