//! Physical keys on Linux and Windows.
//!
//! A controller names a key by its W3C "code" (`KeyA`, `ArrowLeft`): the place on the
//! keyboard, not the letter. The host presses the key at that place, so the host's own
//! keyboard layout decides which letter appears, as it does for the keyboard on its desk.

/// One key: its W3C code, its Linux evdev number, and its Windows scan code (set 1) with
/// whether that code needs the "extended" prefix. A Windows code of 0 means "no such key".
pub struct Key {
    pub code: &'static str,
    pub evdev: u16,
    pub windows: u16,
    pub extended: bool,
}

const fn k(code: &'static str, evdev: u16, windows: u16, extended: bool) -> Key {
    Key { code, evdev, windows, extended }
}

/// The keys of a full keyboard. Keys 1 to 88 have the same number on Linux and Windows.
#[rustfmt::skip]
pub const KEYS: &[Key] = &[
    k("Escape", 1, 1, false), k("Digit1", 2, 2, false), k("Digit2", 3, 3, false), k("Digit3", 4, 4, false),
    k("Digit4", 5, 5, false), k("Digit5", 6, 6, false), k("Digit6", 7, 7, false), k("Digit7", 8, 8, false),
    k("Digit8", 9, 9, false), k("Digit9", 10, 10, false), k("Digit0", 11, 11, false), k("Minus", 12, 12, false),
    k("Equal", 13, 13, false), k("Backspace", 14, 14, false), k("Tab", 15, 15, false),
    k("KeyQ", 16, 16, false), k("KeyW", 17, 17, false), k("KeyE", 18, 18, false), k("KeyR", 19, 19, false),
    k("KeyT", 20, 20, false), k("KeyY", 21, 21, false), k("KeyU", 22, 22, false), k("KeyI", 23, 23, false),
    k("KeyO", 24, 24, false), k("KeyP", 25, 25, false), k("BracketLeft", 26, 26, false), k("BracketRight", 27, 27, false),
    k("Enter", 28, 28, false), k("ControlLeft", 29, 29, false),
    k("KeyA", 30, 30, false), k("KeyS", 31, 31, false), k("KeyD", 32, 32, false), k("KeyF", 33, 33, false),
    k("KeyG", 34, 34, false), k("KeyH", 35, 35, false), k("KeyJ", 36, 36, false), k("KeyK", 37, 37, false),
    k("KeyL", 38, 38, false), k("Semicolon", 39, 39, false), k("Quote", 40, 40, false), k("Backquote", 41, 41, false),
    k("ShiftLeft", 42, 42, false), k("Backslash", 43, 43, false),
    k("KeyZ", 44, 44, false), k("KeyX", 45, 45, false), k("KeyC", 46, 46, false), k("KeyV", 47, 47, false),
    k("KeyB", 48, 48, false), k("KeyN", 49, 49, false), k("KeyM", 50, 50, false), k("Comma", 51, 51, false),
    k("Period", 52, 52, false), k("Slash", 53, 53, false), k("ShiftRight", 54, 54, false),
    k("NumpadMultiply", 55, 55, false), k("AltLeft", 56, 56, false), k("Space", 57, 57, false), k("CapsLock", 58, 58, false),
    k("F1", 59, 59, false), k("F2", 60, 60, false), k("F3", 61, 61, false), k("F4", 62, 62, false), k("F5", 63, 63, false),
    k("F6", 64, 64, false), k("F7", 65, 65, false), k("F8", 66, 66, false), k("F9", 67, 67, false), k("F10", 68, 68, false),
    k("NumLock", 69, 69, false), k("ScrollLock", 70, 70, false),
    k("Numpad7", 71, 71, false), k("Numpad8", 72, 72, false), k("Numpad9", 73, 73, false), k("NumpadSubtract", 74, 74, false),
    k("Numpad4", 75, 75, false), k("Numpad5", 76, 76, false), k("Numpad6", 77, 77, false), k("NumpadAdd", 78, 78, false),
    k("Numpad1", 79, 79, false), k("Numpad2", 80, 80, false), k("Numpad3", 81, 81, false), k("Numpad0", 82, 82, false),
    k("NumpadDecimal", 83, 83, false), k("IntlBackslash", 86, 86, false), k("F11", 87, 87, false), k("F12", 88, 88, false),
    k("NumpadEnter", 96, 0x1c, true), k("ControlRight", 97, 0x1d, true), k("NumpadDivide", 98, 0x35, true),
    k("PrintScreen", 99, 0x37, true), k("AltRight", 100, 0x38, true), k("Home", 102, 0x47, true),
    k("ArrowUp", 103, 0x48, true), k("PageUp", 104, 0x49, true), k("ArrowLeft", 105, 0x4b, true),
    k("ArrowRight", 106, 0x4d, true), k("End", 107, 0x4f, true), k("ArrowDown", 108, 0x50, true),
    k("PageDown", 109, 0x51, true), k("Insert", 110, 0x52, true), k("Delete", 111, 0x53, true),
    // Pause has no single scan code on Windows.
    k("Pause", 119, 0, false),
    k("MetaLeft", 125, 0x5b, true), k("MetaRight", 126, 0x5c, true), k("ContextMenu", 127, 0x5d, true),
];

pub fn find(code: &str) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.code == code)
}

/// The key at a Linux evdev number. For a controller that reads its own keyboard.
pub fn from_evdev(number: u16) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.evdev == number)
}

/// The key at a Windows scan code.
pub fn from_windows(scan: u16, extended: bool) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.windows == scan && key.extended == extended && scan != 0)
}

/// Whether this key press completes Ctrl+Alt+Delete. Windows takes that combination only
/// from the system itself, never as ordinary typed keys, so a host handles it apart.
pub fn secure_attention(control_held: bool, alt_held: bool, code: &str, down: bool) -> bool {
    down && control_held && alt_held && matches!(code, "Delete" | "NumpadDecimal")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_table_has_no_repeats() {
        let codes: HashSet<_> = KEYS.iter().map(|k| k.code).collect();
        let evdev: HashSet<_> = KEYS.iter().map(|k| k.evdev).collect();
        let windows: HashSet<_> = KEYS.iter().filter(|k| k.windows != 0).map(|k| (k.windows, k.extended)).collect();
        assert_eq!(codes.len(), KEYS.len());
        assert_eq!(evdev.len(), KEYS.len());
        assert_eq!(windows.len(), KEYS.len() - 1);
    }

    #[test]
    fn well_known_keys() {
        assert_eq!(find("KeyA").map(|k| (k.evdev, k.windows)), Some((30, 0x1e)));
        assert_eq!(find("Enter").map(|k| k.evdev), Some(28));
        assert_eq!(find("ArrowLeft").map(|k| (k.evdev, k.windows, k.extended)), Some((105, 0x4b, true)));
        assert_eq!(find("Delete").map(|k| (k.windows, k.extended)), Some((0x53, true)));
        assert!(find("NoSuchKey").is_none());
        assert_eq!(from_evdev(30).map(|k| k.code), Some("KeyA"));
        assert_eq!(from_windows(0x1c, true).map(|k| k.code), Some("NumpadEnter"));
        assert_eq!(from_windows(0x1c, false).map(|k| k.code), Some("Enter"));
        assert!(from_windows(0, false).is_none());
        // Every name fits the rule the control channel checks before it gets here.
        assert!(KEYS.iter().all(|k| k.code.len() <= 32 && k.code.bytes().all(|b| b.is_ascii_alphanumeric())));
    }

    #[test]
    fn ctrl_alt_delete_is_the_press_of_delete_with_both_held() {
        assert!(secure_attention(true, true, "Delete", true));
        assert!(secure_attention(true, true, "NumpadDecimal", true), "the Del key of the number block counts, as on a real keyboard");
        assert!(!secure_attention(true, true, "Delete", false), "letting go is not a second one");
        assert!(!secure_attention(false, true, "Delete", true));
        assert!(!secure_attention(true, false, "Delete", true));
        assert!(!secure_attention(true, true, "Backspace", true));
    }
}
