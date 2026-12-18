//! What the operating system lets this app do. The engine never asks on its own: an app
//! asks when the person turns the feature on.

/// "granted", "denied" or "unknown".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub screen: &'static str,
    pub control: &'static str,
}

pub fn current() -> Permissions {
    #[cfg(target_os = "macos")]
    {
        let word = |ok: bool| if ok { "granted" } else { "denied" };
        Permissions { screen: word(crate::macos::screen_allowed()), control: word(crate::macos::accessibility_allowed()) }
    }
    #[cfg(target_os = "linux")]
    {
        Permissions { screen: crate::linux::screen(), control: if crate::linux::control_allowed() { "granted" } else { "denied" } }
    }
    // Windows asks for neither.
    #[cfg(windows)]
    {
        Permissions { screen: "granted", control: "granted" }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    Permissions { screen: "unknown", control: "unknown" }
}

/// Shows the system's own request for screen recording, if it was never answered.
pub fn request_screen() -> bool {
    #[cfg(target_os = "macos")]
    return crate::macos::request_screen();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Shows the system's own request to let this app control the computer.
pub fn request_control() -> bool {
    #[cfg(target_os = "macos")]
    return crate::macos::request_accessibility();
    #[cfg(not(target_os = "macos"))]
    false
}
