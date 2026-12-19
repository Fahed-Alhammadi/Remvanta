//! Windows: input applied with SendInput.
//!
//! Windows has no permission to ask for. Its own rule applies instead: a program cannot
//! send input to a window that runs with higher rights than itself (an elevated program,
//! the secure desktop of a UAC prompt, the sign-in screen).
//!
//! NOT BUILT OR RUN YET: this file was written on a Mac. Build and test it on Windows
//! before trusting it.

use std::collections::HashSet;

use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN};

use crate::input::{Button, InputEvent, InputSink};

/// One notch of a mouse wheel.
const WHEEL_DELTA: f64 = 120.0;

#[derive(Default)]
pub struct SystemInput {
    keys: HashSet<(u16, bool)>,
    buttons: HashSet<u8>,
}

fn send(input: INPUT) {
    // SAFETY: one fully initialised INPUT is passed with its exact size.
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
}

/// A mouse event. With a position, x and y run from 0 to 65535 across the primary screen,
/// which is the screen that is shared until another one is chosen.
fn mouse(flags: u32, position: Option<(f64, f64)>, data: i32) {
    let (mut flags, mut dx, mut dy) = (flags, 0, 0);
    if let Some((x, y)) = position {
        flags |= MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE;
        dx = (x * 65535.0).round() as i32;
        dy = (y * 65535.0).round() as i32;
        // With more than one screen: inside the one that is shared. Its pictures say where
        // it lies on the whole desktop, counted from the desktop's top left corner, and
        // the position is then given across the whole desktop.
        // SAFETY: GetSystemMetrics takes a constant and returns a number.
        let (all_width, all_height) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
        if let Some(shared) = crate::capture::shared()
            && all_width > 1
            && all_height > 1
        {
            let across = |fraction: f64, start: i32, size: i32, all: i32| {
                ((f64::from(start) + fraction * f64::from(size - 1)) * 65535.0 / f64::from(all - 1)).round().clamp(0.0, 65535.0) as i32
            };
            flags |= MOUSEEVENTF_VIRTUALDESK;
            dx = across(x, shared.left, shared.width, all_width);
            dy = across(y, shared.top, shared.height, all_height);
        }
    }
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    });
}

fn key(scan: u16, extended: bool, down: bool) {
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: 0, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    });
}

fn button_flags(button: u8, down: bool) -> u32 {
    match (button, down) {
        (0, true) => MOUSEEVENTF_LEFTDOWN,
        (0, false) => MOUSEEVENTF_LEFTUP,
        (1, true) => MOUSEEVENTF_RIGHTDOWN,
        (1, false) => MOUSEEVENTF_RIGHTUP,
        (_, true) => MOUSEEVENTF_MIDDLEDOWN,
        (_, false) => MOUSEEVENTF_MIDDLEUP,
    }
}

impl InputSink for SystemInput {
    fn apply(&mut self, event: &InputEvent) {
        match event {
            InputEvent::Move { x, y } => mouse(0, Some((*x, *y)), 0),
            InputEvent::Button { button, down, x, y } => {
                let number = match button {
                    Button::Left => 0,
                    Button::Right => 1,
                    Button::Middle => 2,
                };
                if *down {
                    self.buttons.insert(number);
                } else if !self.buttons.remove(&number) {
                    return;
                }
                mouse(button_flags(number, *down), Some((*x, *y)), 0);
            }
            InputEvent::Scroll { dx, dy } => {
                if *dy != 0.0 {
                    // Positive is away from the user, towards the top of the document.
                    mouse(MOUSEEVENTF_WHEEL, None, (dy * WHEEL_DELTA).round() as i32);
                }
                if *dx != 0.0 {
                    // Windows counts positive as right; the contract counts positive as left.
                    mouse(MOUSEEVENTF_HWHEEL, None, (-dx * WHEEL_DELTA).round() as i32);
                }
            }
            InputEvent::Key { code, down } => {
                let Some(found) = crate::keys::find(code) else { return };
                if found.windows == 0 {
                    return;
                }
                let held = (found.windows, found.extended);
                if *down {
                    self.keys.insert(held);
                } else if !self.keys.remove(&held) {
                    return;
                }
                key(found.windows, found.extended, *down);
            }
            InputEvent::Release => self.release_all(),
        }
    }

    fn release_all(&mut self) {
        for (scan, extended) in std::mem::take(&mut self.keys) {
            key(scan, extended, false);
        }
        for button in std::mem::take(&mut self.buttons) {
            mouse(button_flags(button, false), None, 0);
        }
    }
}
