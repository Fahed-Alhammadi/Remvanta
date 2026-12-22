//! Linux: input applied through the X server's XTEST extension.
//!
//! This works in an X11 session. In a Wayland session an app cannot inject input this way
//! (the compositor decides), so control is reported as not available there.

use std::collections::HashSet;

use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, Window},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

use crate::input::{Button, InputEvent, InputSink};

/// True in a Wayland session, where XTEST would only reach X11 programs.
pub(crate) fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
}

fn connect() -> Option<(RustConnection, Window, f64, f64)> {
    if wayland() {
        return None;
    }
    let (connection, screen) = x11rb::connect(None).ok()?;
    connection.xtest_get_version(2, 2).ok()?.reply().ok()?;
    let screen = connection.setup().roots.get(screen)?;
    let (root, width, height) = (screen.root, f64::from(screen.width_in_pixels), f64::from(screen.height_in_pixels));
    Some((connection, root, width, height))
}

/// True when there is an X server that takes test input.
pub fn control_allowed() -> bool {
    connect().is_some()
}

/// "granted" where the X server lets any client read the screen, "unknown" under Wayland,
/// where the system asks the person each time.
pub fn screen() -> &'static str {
    if wayland() {
        "unknown"
    } else if std::env::var_os("DISPLAY").is_some() {
        "granted"
    } else {
        "denied"
    }
}

pub struct SystemInput {
    connection: RustConnection,
    root: Window,
    width: f64,
    height: f64,
    keys: HashSet<u8>,
    buttons: HashSet<u8>,
}

impl SystemInput {
    pub fn new() -> Option<Self> {
        let (connection, root, width, height) = connect()?;
        Some(SystemInput { connection, root, width, height, keys: HashSet::new(), buttons: HashSet::new() })
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        let _ = self.connection.xtest_fake_input(kind, detail, x11rb::CURRENT_TIME, self.root, x, y, 0);
    }

    fn pointer(&self, x: f64, y: f64) {
        // Inside the screen that is shared, which is one of several when the X server has
        // more than one monitor. Before the first picture: the whole X screen.
        let (left, top, width, height) = match crate::capture::shared() {
            Some(s) => (f64::from(s.left), f64::from(s.top), f64::from(s.width), f64::from(s.height)),
            None => (0.0, 0.0, self.width, self.height),
        };
        let at = |fraction: f64, start: f64, size: f64, all: f64| (start + fraction * (size - 1.0)).round().clamp(0.0, all - 1.0) as i16;
        // detail 0: the position is absolute.
        self.fake(MOTION_NOTIFY_EVENT, 0, at(x, left, width, self.width), at(y, top, height, self.height));
    }

    fn click(&self, button: u8) {
        self.fake(BUTTON_PRESS_EVENT, button, 0, 0);
        self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
    }
}

impl InputSink for SystemInput {
    fn apply(&mut self, event: &InputEvent) {
        match event {
            InputEvent::Move { x, y } => self.pointer(*x, *y),
            InputEvent::Button { button, down, x, y } => {
                self.pointer(*x, *y);
                let number = match button {
                    Button::Left => 1,
                    Button::Middle => 2,
                    Button::Right => 3,
                };
                if *down {
                    self.buttons.insert(number);
                    self.fake(BUTTON_PRESS_EVENT, number, 0, 0);
                } else if self.buttons.remove(&number) {
                    self.fake(BUTTON_RELEASE_EVENT, number, 0, 0);
                }
            }
            InputEvent::Scroll { dx, dy } => {
                // X has no scroll amount: a wheel step is a click of button 4 to 7.
                let steps = |v: f64| (v.abs().round() as u32).min(100);
                for _ in 0..steps(*dy) {
                    self.click(if *dy > 0.0 { 4 } else { 5 });
                }
                for _ in 0..steps(*dx) {
                    self.click(if *dx > 0.0 { 6 } else { 7 });
                }
            }
            InputEvent::Key { code, down } => {
                let Some(key) = crate::keys::find(code) else { return };
                // An X key code is the kernel's key number plus 8.
                let Ok(keycode) = u8::try_from(key.evdev + 8) else { return };
                if *down {
                    self.keys.insert(keycode);
                    self.fake(KEY_PRESS_EVENT, keycode, 0, 0);
                } else if self.keys.remove(&keycode) {
                    self.fake(KEY_RELEASE_EVENT, keycode, 0, 0);
                }
            }
            InputEvent::Release => return self.release_all(),
        }
        let _ = self.connection.flush();
    }

    fn release_all(&mut self) {
        for keycode in std::mem::take(&mut self.keys) {
            self.fake(KEY_RELEASE_EVENT, keycode, 0, 0);
        }
        for button in std::mem::take(&mut self.buttons) {
            self.fake(BUTTON_RELEASE_EVENT, button, 0, 0);
        }
        let _ = self.connection.flush();
    }
}
