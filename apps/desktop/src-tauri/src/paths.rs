//! Where this installation keeps its identity. The folders are the ones the apps before
//! 0.4.0 used, so a computer that was added stays added.

use std::path::{Path, PathBuf};

/// A development build is a different app: its own name and its own folder.
pub const DEV: bool = cfg!(debug_assertions);

pub fn app_name(dev: bool) -> &'static str {
    if dev { "Remvanta Dev" } else { "Remvanta" }
}

/// The state folder under the system's folder for app data (`data`: Application Support
/// on a Mac, `%LOCALAPPDATA%` on Windows, `~/.local/share` on Linux).
pub fn state_dir(system: &str, data: &Path, dev: bool) -> PathBuf {
    match system {
        // The Qt app kept it under its organization's name and then its own.
        "linux" => data.join("Remvanta").join(app_name(dev)),
        _ => data.join(app_name(dev)),
    }
}

/// Where files received in a session are saved: a folder of its own inside Downloads.
pub fn received_dir(downloads: &Path, dev: bool) -> PathBuf {
    downloads.join(app_name(dev))
}

pub fn system() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_of_the_apps_before_0_4_0_are_kept() {
        assert_eq!(
            state_dir("macos", Path::new("/Users/a/Library/Application Support"), false),
            Path::new("/Users/a/Library/Application Support/Remvanta")
        );
        assert_eq!(state_dir("windows", Path::new("C:/Users/a/AppData/Local"), false), Path::new("C:/Users/a/AppData/Local/Remvanta"));
        assert_eq!(state_dir("linux", Path::new("/home/a/.local/share"), false), Path::new("/home/a/.local/share/Remvanta/Remvanta"));
    }

    #[test]
    fn a_development_build_never_shares_a_folder_with_the_installed_app() {
        for system in ["macos", "windows", "linux"] {
            let data = Path::new("/data");
            assert_ne!(state_dir(system, data, true), state_dir(system, data, false), "{system}");
            assert!(state_dir(system, data, true).ends_with("Remvanta Dev"), "{system}");
        }
        assert_ne!(received_dir(Path::new("/d"), true), received_dir(Path::new("/d"), false));
    }
}
