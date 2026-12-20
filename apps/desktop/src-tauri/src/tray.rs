//! The icon in the system tray (the menu bar on a Mac): the app keeps running there when
//! its window is closed, so this computer stays reachable.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

use crate::{paths, windows};

/// The first line of the tray's menu: whether this computer can be reached right now.
pub fn status(enrolled: bool, online: bool, hosting: bool, shared: usize) -> &'static str {
    match (enrolled, online, hosting, shared) {
        (false, ..) => "This computer is not added yet",
        (true, _, _, 1..) => "Someone is connected to this computer",
        (true, false, ..) => "Not connected to your server",
        (true, true, false, _) => "Requests to connect are turned off",
        (true, true, true, _) => "This computer can be reached",
    }
}

const STATUS: &str = "status";
const OPEN: &str = "open";
const QUIT: &str = "quit";

/// The status line of the menu, kept so that it can be changed later.
pub struct Tray(MenuItem<tauri::Wry>);

impl Tray {
    pub fn say(&self, text: &str) {
        let _ = self.0.set_text(text);
    }
}

/// Puts the icon in the tray. Where the system has no tray (a Linux desktop without the
/// indicator library), the app goes on without one: starting it again shows its window.
pub fn start(app: &AppHandle) {
    // The library that draws the icon on Linux stops the program when it is missing.
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| build(app)));
    match made {
        Ok(Ok(tray)) => {
            app.manage(tray);
        }
        Ok(Err(error)) => eprintln!("remvanta: no tray icon: {error}"),
        Err(_) => eprintln!("remvanta: no tray icon on this desktop"),
    }
}

fn build(app: &AppHandle) -> tauri::Result<Tray> {
    let name = paths::app_name(paths::DEV);
    let status = MenuItem::with_id(app, STATUS, status(false, false, true, 0), false, None::<&str>)?;
    let open = MenuItem::with_id(app, OPEN, format!("Open {name}"), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&status, &PredefinedMenuItem::separator(app)?, &open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip(name).menu(&menu).show_menu_on_left_click(true).on_menu_event(|app, event| {
        match event.id().as_ref() {
            OPEN => {
                let _ = windows::main(app);
            }
            QUIT => app.exit(0),
            _ => {}
        }
    });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(Tray(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_says_whether_this_computer_can_be_reached() {
        assert_eq!(status(false, true, true, 0), "This computer is not added yet");
        assert_eq!(status(true, false, true, 0), "Not connected to your server");
        assert_eq!(status(true, true, false, 0), "Requests to connect are turned off");
        assert_eq!(status(true, true, true, 0), "This computer can be reached");
        assert_eq!(status(true, true, true, 1), "Someone is connected to this computer");
        assert_eq!(status(true, false, true, 1), "Someone is connected to this computer");
    }
}
