//! The icon in the system tray (the menu bar on a Mac): the app keeps running there when
//! its window is closed, so this computer stays reachable.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager};

use crate::standing::{Kind, Standing};
use crate::{paths, windows};

/// The first line of the tray's menu: whether this computer can be reached right now.
pub fn status(now: &Standing) -> &'static str {
    match now.kind {
        _ if !now.connected.is_empty() => "Someone is connected to this computer",
        Kind::Connected => "This computer can be reached",
        _ if now.by_address => "This computer can be reached by its address",
        Kind::Starting => "Starting",
        Kind::NotAdded => "This computer is not added yet",
        Kind::Asking => "Waiting for you to accept this computer",
        Kind::NotConnected => "Not connected to your server",
        Kind::Removed => "This computer was removed from your server",
        Kind::ServiceStopped => "The Remvanta service is not running",
        Kind::NoScreen => "This screen cannot be shared",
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
    let status = MenuItem::with_id(app, STATUS, status(&Standing::default()), false, None::<&str>)?;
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
        let line = |kind| status(&Standing { kind, ..Standing::default() });
        assert_eq!(line(Kind::Starting), "Starting");
        assert_eq!(line(Kind::NotAdded), "This computer is not added yet");
        assert_eq!(line(Kind::NotConnected), "Not connected to your server");
        assert_eq!(line(Kind::Connected), "This computer can be reached");
        assert_eq!(line(Kind::ServiceStopped), "The Remvanta service is not running");
        let by_address = |kind| status(&Standing { kind, by_address: true, ..Standing::default() });
        assert_eq!(by_address(Kind::NotAdded), "This computer can be reached by its address");
        assert_eq!(by_address(Kind::NotConnected), "This computer can be reached by its address");
        assert_eq!(by_address(Kind::Connected), "This computer can be reached");
        for kind in [Kind::Connected, Kind::NotConnected, Kind::NotAdded] {
            let now = Standing { kind, by_address: true, connected: vec!["Chrome".into()], ..Standing::default() };
            assert_eq!(status(&now), "Someone is connected to this computer");
        }
    }
}
