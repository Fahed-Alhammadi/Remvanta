//! macOS: permissions, and input applied with Quartz events.

use std::{
    collections::HashSet,
    ffi::c_void,
    time::{Duration, Instant},
};

use core_graphics::{
    display::CGDisplay,
    event::{CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField, ScrollEventUnit},
    event_source::{CGEventSource, CGEventSourceStateID},
    geometry::CGPoint,
};

use crate::input::{Button, InputEvent, InputSink};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
    static kAXTrustedCheckOptionPrompt: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFRelease(object: *const c_void);
}

pub fn screen_allowed() -> bool {
    // SAFETY: takes no arguments and only reads the app's privacy state.
    unsafe { CGPreflightScreenCaptureAccess() }
}

pub fn request_screen() -> bool {
    // SAFETY: takes no arguments; shows the system's request once per app.
    unsafe { CGRequestScreenCaptureAccess() }
}

pub fn accessibility_allowed() -> bool {
    // SAFETY: takes no arguments and only reads the app's privacy state.
    unsafe { AXIsProcessTrusted() }
}

pub fn request_accessibility() -> bool {
    // SAFETY: the dictionary holds one constant key and one constant value, is created
    // with the callbacks for CF types, and is released after the call.
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let options = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let trusted = AXIsProcessTrustedWithOptions(options);
        if !options.is_null() {
            CFRelease(options);
        }
        trusted
    }
}

/// The virtual key for a W3C `code`, on any Mac keyboard (these are positions, not letters).
fn key_code(code: &str) -> Option<u16> {
    Some(match code {
        "KeyA" => 0,
        "KeyS" => 1,
        "KeyD" => 2,
        "KeyF" => 3,
        "KeyH" => 4,
        "KeyG" => 5,
        "KeyZ" => 6,
        "KeyX" => 7,
        "KeyC" => 8,
        "KeyV" => 9,
        "IntlBackslash" => 10,
        "KeyB" => 11,
        "KeyQ" => 12,
        "KeyW" => 13,
        "KeyE" => 14,
        "KeyR" => 15,
        "KeyY" => 16,
        "KeyT" => 17,
        "Digit1" => 18,
        "Digit2" => 19,
        "Digit3" => 20,
        "Digit4" => 21,
        "Digit6" => 22,
        "Digit5" => 23,
        "Equal" => 24,
        "Digit9" => 25,
        "Digit7" => 26,
        "Minus" => 27,
        "Digit8" => 28,
        "Digit0" => 29,
        "BracketRight" => 30,
        "KeyO" => 31,
        "KeyU" => 32,
        "BracketLeft" => 33,
        "KeyI" => 34,
        "KeyP" => 35,
        "Enter" => 36,
        "KeyL" => 37,
        "KeyJ" => 38,
        "Quote" => 39,
        "KeyK" => 40,
        "Semicolon" => 41,
        "Backslash" => 42,
        "Comma" => 43,
        "Slash" => 44,
        "KeyN" => 45,
        "KeyM" => 46,
        "Period" => 47,
        "Tab" => 48,
        "Space" => 49,
        "Backquote" => 50,
        "Backspace" => 51,
        "Escape" => 53,
        "MetaRight" => 54,
        "MetaLeft" => 55,
        "ShiftLeft" => 56,
        "CapsLock" => 57,
        "AltLeft" => 58,
        "ControlLeft" => 59,
        "ShiftRight" => 60,
        "AltRight" => 61,
        "ControlRight" => 62,
        "F17" => 64,
        "NumpadDecimal" => 65,
        "NumpadMultiply" => 67,
        "NumpadAdd" => 69,
        "NumLock" => 71,
        "NumpadDivide" => 75,
        "NumpadEnter" => 76,
        "NumpadSubtract" => 78,
        "F18" => 79,
        "F19" => 80,
        "NumpadEqual" => 81,
        "Numpad0" => 82,
        "Numpad1" => 83,
        "Numpad2" => 84,
        "Numpad3" => 85,
        "Numpad4" => 86,
        "Numpad5" => 87,
        "Numpad6" => 88,
        "Numpad7" => 89,
        "F20" => 90,
        "Numpad8" => 91,
        "Numpad9" => 92,
        "F5" => 96,
        "F6" => 97,
        "F7" => 98,
        "F3" => 99,
        "F8" => 100,
        "F9" => 101,
        "F11" => 103,
        "F13" => 105,
        "F16" => 106,
        "F14" => 107,
        "F10" => 109,
        "F12" => 111,
        "F15" => 113,
        "Insert" => 114,
        "Home" => 115,
        "PageUp" => 116,
        "Delete" => 117,
        "F4" => 118,
        "End" => 119,
        "F2" => 120,
        "PageDown" => 121,
        "F1" => 122,
        "ArrowLeft" => 123,
        "ArrowRight" => 124,
        "ArrowDown" => 125,
        "ArrowUp" => 126,
        _ => return None,
    })
}

fn modifier(code: &str) -> Option<CGEventFlags> {
    Some(match code {
        "ShiftLeft" | "ShiftRight" => CGEventFlags::CGEventFlagShift,
        "ControlLeft" | "ControlRight" => CGEventFlags::CGEventFlagControl,
        "AltLeft" | "AltRight" => CGEventFlags::CGEventFlagAlternate,
        "MetaLeft" | "MetaRight" => CGEventFlags::CGEventFlagCommand,
        _ => return None,
    })
}

#[derive(Default)]
pub struct SystemInput {
    keys: HashSet<String>,
    buttons: Vec<Button>,
    last: (f64, f64),
    /// For double and triple clicks: the button, when and where it last went down, and
    /// how many times in a row.
    click: Option<(Button, Instant, (f64, f64), i64)>,
}

impl SystemInput {
    fn source() -> Option<CGEventSource> {
        CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()
    }

    fn point(x: f64, y: f64) -> CGPoint {
        // The screen that is shared, when the system said which one it is; else the main one.
        let shared = crate::capture::shared().and_then(|s| s.source).and_then(|id| u32::try_from(id).ok()).map(CGDisplay::new);
        let bounds = shared
            .map(|d| d.bounds())
            .filter(|b| b.size.width >= 2.0 && b.size.height >= 2.0)
            .unwrap_or_else(|| CGDisplay::main().bounds());
        CGPoint::new(bounds.origin.x + x * (bounds.size.width - 1.0), bounds.origin.y + y * (bounds.size.height - 1.0))
    }

    fn flags(&self) -> CGEventFlags {
        self.keys.iter().filter_map(|k| modifier(k)).fold(CGEventFlags::CGEventFlagNull, |all, f| all | f)
    }

    fn mouse(&self, kind: CGEventType, button: CGMouseButton, x: f64, y: f64, clicks: i64) {
        let Some(source) = Self::source() else { return };
        let Ok(event) = CGEvent::new_mouse_event(source, kind, Self::point(x, y), button) else { return };
        event.set_flags(self.flags());
        if clicks > 0 {
            event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, clicks);
        }
        event.post(CGEventTapLocation::HID);
    }

    fn key(&self, code: &str, down: bool) {
        let (Some(source), Some(key)) = (Self::source(), key_code(code)) else { return };
        let Ok(event) = CGEvent::new_keyboard_event(source, key, down) else { return };
        event.set_flags(self.flags());
        event.post(CGEventTapLocation::HID);
    }

    fn kinds(button: Button) -> (CGEventType, CGEventType, CGEventType, CGMouseButton) {
        match button {
            Button::Left => (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGEventType::LeftMouseDragged, CGMouseButton::Left),
            Button::Right => (CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGEventType::RightMouseDragged, CGMouseButton::Right),
            Button::Middle => {
                (CGEventType::OtherMouseDown, CGEventType::OtherMouseUp, CGEventType::OtherMouseDragged, CGMouseButton::Center)
            }
        }
    }
}

impl InputSink for SystemInput {
    fn apply(&mut self, event: &InputEvent) {
        match event {
            InputEvent::Move { x, y } => {
                self.last = (*x, *y);
                match self.buttons.last() {
                    Some(held) => {
                        let (_, _, dragged, button) = Self::kinds(*held);
                        self.mouse(dragged, button, *x, *y, 0);
                    }
                    None => self.mouse(CGEventType::MouseMoved, CGMouseButton::Left, *x, *y, 0),
                }
            }
            InputEvent::Button { button, down, x, y } => {
                self.last = (*x, *y);
                let (pressed, released, _, cg) = Self::kinds(*button);
                if *down {
                    let now = Instant::now();
                    let count = match self.click {
                        Some((b, at, (px, py), n))
                            if b == *button
                                && now.duration_since(at) < Duration::from_millis(500)
                                && (px - x).abs() < 0.01
                                && (py - y).abs() < 0.01 =>
                        {
                            (n + 1).min(3)
                        }
                        _ => 1,
                    };
                    self.click = Some((*button, now, (*x, *y), count));
                    if !self.buttons.contains(button) {
                        self.buttons.push(*button);
                    }
                    self.mouse(pressed, cg, *x, *y, count);
                } else if let Some(at) = self.buttons.iter().position(|b| b == button) {
                    // A release without a press here is not passed on.
                    self.buttons.remove(at);
                    let count = self.click.map(|c| c.3).unwrap_or(1);
                    self.mouse(released, cg, *x, *y, count);
                }
            }
            InputEvent::Scroll { dx, dy } => {
                let Some(source) = Self::source() else { return };
                if let Ok(event) = CGEvent::new_scroll_event(source, ScrollEventUnit::LINE, 2, dy.round() as i32, dx.round() as i32, 0) {
                    event.set_flags(self.flags());
                    event.post(CGEventTapLocation::HID);
                }
            }
            InputEvent::Key { code, down } => {
                if key_code(code).is_none() {
                    return;
                }
                if *down {
                    self.keys.insert(code.clone());
                    self.key(code, true);
                } else if self.keys.remove(code) {
                    self.key(code, false);
                }
            }
            InputEvent::Release => self.release_all(),
        }
    }

    fn release_all(&mut self) {
        let (x, y) = self.last;
        for button in std::mem::take(&mut self.buttons) {
            let (_, released, _, cg) = Self::kinds(button);
            self.mouse(released, cg, x, y, 1);
        }
        // Ordinary keys first, modifiers last, so nothing is typed with a stale modifier.
        let mut keys: Vec<String> = std::mem::take(&mut self.keys).into_iter().collect();
        keys.sort_by_key(|k| modifier(k).is_some());
        for key in keys {
            self.key(&key, false);
        }
        self.click = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_position_is_distinct() {
        let codes = [
            "KeyA",
            "KeyZ",
            "Digit0",
            "Digit5",
            "Digit6",
            "Enter",
            "Space",
            "Tab",
            "Escape",
            "Backspace",
            "Delete",
            "ArrowUp",
            "ArrowDown",
            "ArrowLeft",
            "ArrowRight",
            "ShiftLeft",
            "ShiftRight",
            "MetaLeft",
            "AltLeft",
            "ControlLeft",
            "F1",
            "F12",
            "Home",
            "End",
            "PageUp",
            "PageDown",
        ];
        let mut seen = HashSet::new();
        for code in codes {
            assert!(seen.insert(key_code(code).unwrap_or_else(|| panic!("{code} has no key"))), "{code} shares a key");
        }
        assert_eq!(key_code("NoSuchKey"), None);
        assert!(modifier("ShiftLeft").is_some() && modifier("KeyA").is_none());
    }
}
