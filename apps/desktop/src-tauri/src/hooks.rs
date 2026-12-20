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
