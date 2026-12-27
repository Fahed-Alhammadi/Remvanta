//! Options for tests and screenshots. Only a development build reads them.

/// The value of `REMVANTA_<NAME>`, in a development build and when it is not empty.
pub fn dev_option(name: &str) -> Option<String> {
    if !crate::paths::DEV {
        return None;
    }
    std::env::var(format!("REMVANTA_{name}")).ok().filter(|v| !v.is_empty())
}

#[tauri::command]
pub fn dev_option_of(name: String) -> String {
    dev_option(&name).unwrap_or_default()
}

/// Test hook `REMVANTA_WINDOW_DUMP=<file>`: the page hands over its text, which is written
/// there, so a test can read what a person would see.
#[tauri::command]
pub fn window_dump(text: String, part: String) {
    // A window other than the main one writes next to it: `<file>.<part>`.
    if let Some(path) = dev_option("WINDOW_DUMP")
        && part.bytes().all(|b| b.is_ascii_lowercase())
    {
        let _ = std::fs::write(if part.is_empty() { path } else { format!("{path}.{part}") }, text);
    }
}

/// Test hook for the trial of a new version, in a development build only: the file named by
/// `REMVANTA_TRIAL_TEST`, or `trial-test` in the service's folder, which only an administrator
/// can write. Each line is a name and a value:
/// - `start`, `reach`, `steady`: the version that tries waits this many seconds;
/// - `break exit|hang|offline|helper`: how the version that is tried is broken;
/// - `says 99.0.0`: the version it says it is;
/// - `every 20`: the service looks for a new version after so many seconds.
pub fn trial(name: &str) -> Option<String> {
    if !crate::paths::DEV {
        return None;
    }
    let file = dev_option("TRIAL_TEST").map(std::path::PathBuf::from).or_else(service_test_file)?;
    let text = std::fs::read_to_string(file).ok()?;
    text.lines().filter_map(|line| line.trim().split_once(' ')).find(|(key, _)| *key == name).map(|(_, value)| value.trim().to_owned())
}

fn service_test_file() -> Option<std::path::PathBuf> {
    #[cfg(any(windows, target_os = "linux"))]
    {
        Some(crate::service::system::real_state_dir().join("service").join("trial-test"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    None
}

/// A version that is broken on purpose, right at its start.
pub fn trial_break() {
    match trial("break").as_deref() {
        Some("exit") => std::process::exit(3),
        // It runs and never says anything. It still ends when it is told to.
        Some("hang") => {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            std::process::exit(0);
        }
        _ => {}
    }
}

/// What a version that is broken on purpose says about itself.
pub fn trial_says(works: &mut crate::trial::Works) {
    if trial("break").as_deref() == Some("offline") {
        works.online = false;
    }
    if let Some(version) = trial("says") {
        works.version = version;
    }
}
