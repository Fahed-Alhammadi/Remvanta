//! Windows: input applied with SendInput.
//!
//! Windows has no permission to ask for. Its own rule applies instead: a program cannot
//! send input to a window that runs with higher rights than itself (an elevated program),
//! and only the system may type on the screens Windows protects (the sign-in screen, the
//! lock screen, the question before a program gets administrator rights). The app in a
//! person's session stops there. The helper of the system service runs as the system and
//! goes on: when its input is refused it moves to the desktop that is on screen and tries
//! once more. Ctrl+Alt+Delete is never typed: the service asks Windows for it. Windows+L does nothing
//! when a program types it: the helper asks Windows to lock.

use std::collections::HashSet;

use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, HDESK, OpenInputDesktop, SetThreadDesktop};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN};

use crate::input::{Button, InputEvent, InputSink};
use crate::keys::{Key, Place, Press};

/// One notch of a mouse wheel.
const WHEEL_DELTA: f64 = 120.0;

#[derive(Default)]
pub struct SystemInput {
    keys: crate::keys::Held,
    buttons: HashSet<u8>,
}

fn send(input: INPUT) {
    // SAFETY: one fully initialised INPUT is passed with its exact size.
    let taken = unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
    if taken == 0 && follow_desktop() {
        // SAFETY: as above.
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
    }
}

thread_local! {
    /// The desktop this thread moved to, kept open while the thread is on it.
    static DESKTOP: std::cell::Cell<HDESK> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// Moves this thread to the desktop that is on screen now. Windows refuses input from a
/// thread on another desktop. Only the system may open the protected desktops, so for the
/// app in a person's session this changes nothing and gives false.
fn follow_desktop() -> bool {
    /// Every right on the desktop (GENERIC_ALL).
    const ALL: u32 = 0x1000_0000;
    // SAFETY: the handle that is opened is either made this thread's desktop and kept in
    // DESKTOP, or closed; the one it replaces is closed after the thread has left it.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, ALL);
        if desktop.is_null() {
            return false;
        }
        if SetThreadDesktop(desktop) == 0 {
            CloseDesktop(desktop);
            return false;
        }
        let before = DESKTOP.replace(desktop);
        if !before.is_null() {
            CloseDesktop(before);
        }
        true
    }
}

/// What to do when Ctrl+Alt+Delete arrives. Windows does it only when its own service
/// asks, so the program around the core says how: the helper of the system service passes
/// the wish on to the service. Without this nothing happens, as on a real keyboard that
/// Windows does not trust.
static SECURE_ATTENTION: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Sets what Ctrl+Alt+Delete does on this computer, once.
pub fn on_secure_attention(action: impl Fn() + Send + Sync + 'static) {
    let _ = SECURE_ATTENTION.set(Box::new(action));
}

fn secure_attention() {
    match SECURE_ATTENTION.get() {
        Some(action) => {
            action();
            log!("input: Ctrl+Alt+Delete was passed on to Windows");
        }
        None => log!("input: Ctrl+Alt+Delete was not sent, only the system service can ask Windows for it"),
    }
}

/// What to do when Windows+L arrives. Only the helper of the system service sets it. In the app of a person's
/// session it must stay unset: the lock screen takes no input from such an app, so nobody far away could
/// unlock the computer again.
static LOCK: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> = std::sync::OnceLock::new();

/// Sets what Windows+L does on this computer, once. It runs on the thread that types, on the desktop on screen.
pub fn on_lock(action: impl Fn() + Send + Sync + 'static) {
    let _ = LOCK.set(Box::new(action));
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

impl SystemInput {
    fn let_go(&mut self, keys: &[Place]) {
        for (scan, extended) in keys {
            key(*scan, *extended, false);
        }
        for button in std::mem::take(&mut self.buttons) {
            mouse(button_flags(button, false), None, 0);
        }
    }

    /// Everything is let go of before, or it would stay held on the lock screen and after it.
    fn lock(&mut self, pressed: &Key) {
        // The Windows key let go of with nothing pressed in between opens the Start menu.
        key(29, false, true);
        key(29, false, false);
        let keys = self.keys.quiet(pressed);
        self.let_go(&keys);
        if let Some(action) = LOCK.get() {
            action();
        }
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
                let press = match self.keys.event(found, *down) {
                    Press::Lock if LOCK.get().is_none() => {
                        log!(
                            "input: Windows+L was typed, which locks nothing: without the system service nobody far away could unlock again"
                        );
                        self.keys.send(found, *down)
                    }
                    press => press,
                };
                match press {
                    Press::Send => key(found.windows, found.extended, *down),
                    Press::Nothing => {}
                    Press::SecureAttention => secure_attention(),
                    Press::Lock => self.lock(found),
                }
            }
            InputEvent::Release => self.release_all(),
        }
    }

    fn release_all(&mut self) {
        let keys = self.keys.release();
        self.let_go(&keys);
    }
}
