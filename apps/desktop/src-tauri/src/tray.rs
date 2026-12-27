//! The icon in the system tray (the menu bar on a Mac): the app keeps running there when
//! its window is closed, so this computer stays reachable. A click opens the panel (`panel.rs`).
//! Linux desktops draw a menu themselves: there it is a short one, except on KDE (`linux_tray.rs`).

use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager};

use crate::paths;
use crate::standing::{Kind, Standing};

/// The line of the tray: whether this computer can be reached right now.
pub fn status(now: &Standing) -> &'static str {
    match now.kind {
        _ if !now.connected.is_empty() => "Someone is connected to this computer",
        Kind::Connected => "This computer can be reached",
        Kind::Starting => "Starting",
        Kind::NotAdded => "This computer is not added yet",
        Kind::Asking => "Waiting for you to accept this computer",
        Kind::NotConnected => "Not connected to your server",
        Kind::Removed => "This computer was removed from your server",
        Kind::ServiceStopped => "The Remvanta service is not running",
        Kind::NoScreen => "This screen cannot be shared",
    }
}

/// One line of the short menu. Without a name it is a line between two groups.
#[cfg(any(target_os = "linux", test))]
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: &'static str,
    pub text: String,
}

#[cfg(any(target_os = "linux", test))]
pub const STATUS: &str = "status";

/// The short menu: what the panel offers elsewhere and needs no picture.
#[cfg(any(target_os = "linux", test))]
pub fn entries(line: &str, name: &str) -> Vec<Entry> {
    let entry = |id, text: &str| Entry { id, text: text.to_owned() };
    vec![
        entry(STATUS, line),
        entry("", ""),
        entry("open", &format!("Open {name}")),
        entry("web", "Open the server's web page"),
        entry("settings", "Settings"),
        entry("", ""),
        entry("quit", &format!("Quit {name}")),
    ]
}

/// Somebody chose a line of the short menu. On the main thread.
#[cfg(target_os = "linux")]
pub fn chosen(app: &AppHandle, id: &str) {
    match id {
        "open" => drop(crate::windows::main(app)),
        "settings" => crate::panel::main_page(app, "settings"),
        "web" => {
            // On no server there is no page to open: the window says how to add this computer.
            if crate::panel::web_page(app).is_err() {
                let _ = crate::windows::main(app);
            }
        }
        "quit" => app.exit(0),
        _ => {}
    }
}

/// The icon as it was made, kept so that its line can be changed later.
pub enum Tray {
    /// Its line is a tooltip.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Icon(TrayIcon),
    /// With the short menu, whose first line it is. The icon goes when it is dropped.
    #[cfg(target_os = "linux")]
    Menu(MenuItem<tauri::Wry>, #[allow(dead_code)] TrayIcon),
    #[cfg(target_os = "linux")]
    Own(crate::linux_tray::Handle),
}

impl Tray {
    pub fn say(&self, text: &str) {
        match self {
            Tray::Icon(icon) => drop(icon.set_tooltip(Some(format!("{}: {text}", paths::app_name(paths::DEV))))),
            #[cfg(target_os = "linux")]
            Tray::Menu(line, _) => drop(line.set_text(text)),
            #[cfg(target_os = "linux")]
            Tray::Own(own) => own.say(text),
        }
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

fn icon(app: &AppHandle) -> TrayIconBuilder<tauri::Wry> {
    let tray = TrayIconBuilder::with_id("main").tooltip(paths::app_name(paths::DEV));
    match app.default_window_icon() {
        Some(icon) => tray.icon(icon.clone()),
        None => tray,
    }
}

#[cfg(not(target_os = "linux"))]
fn build(app: &AppHandle) -> tauri::Result<Tray> {
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
    // Without a menu of its own: the system would open that one instead.
    let tray = icon(app).on_tray_icon_event(|tray, event| {
        // Each click ends with the button let go, also the second one of a double click.
        if let TrayIconEvent::Click { button, button_state: MouseButtonState::Up, rect, .. } = event
            && button != MouseButton::Middle
        {
            crate::panel::clicked(tray.app_handle(), button == MouseButton::Right, Some(&rect));
        }
    });
    Ok(Tray::Icon(tray.build(app)?))
}

#[cfg(target_os = "linux")]
fn build(app: &AppHandle) -> tauri::Result<Tray> {
    if let Some(own) = crate::linux_tray::create(app) {
        return Ok(Tray::Own(own));
    }
    let line = status(&Standing::default());
    let menu = Menu::new(app)?;
    let mut first = None;
    for entry in entries(line, paths::app_name(paths::DEV)) {
        if entry.id.is_empty() {
            menu.append(&PredefinedMenuItem::separator(app)?)?;
            continue;
        }
        let item = MenuItem::with_id(app, entry.id, entry.text, entry.id != STATUS, None::<&str>)?;
        menu.append(&item)?;
        first.get_or_insert(item);
    }
    let tray =
        icon(app).menu(&menu).show_menu_on_left_click(true).on_menu_event(|app, event| chosen(app, event.id().as_ref())).build(app)?;
    let Some(first) = first else { return Ok(Tray::Icon(tray)) };
    Ok(Tray::Menu(first, tray))
}

/// What a click means.
#[derive(Debug, PartialEq)]
pub enum Click {
    Panel,
    Window,
}

/// Tells a double click from two single ones. The first acts at once, so nobody waits for the panel; a second with
/// the same button soon after means the window.
#[derive(Default)]
pub struct Clicks(Option<(Instant, bool)>);

impl Clicks {
    pub fn click(&mut self, right: bool, now: Instant, within: Duration) -> Click {
        if let Some((at, before)) = self.0.take()
            && before == right
            && now.duration_since(at) <= within
        {
            return Click::Window;
        }
        self.0 = Some((now, right));
        Click::Panel
    }

    /// The first click was carried out. Clicks wait meanwhile, and that time does not count.
    pub fn done(&mut self, now: Instant) {
        if let Some((at, _)) = &mut self.0 {
            *at = now;
        }
    }

    /// Whether a click beside the icon is the second one of a double click.
    pub fn second(&mut self, now: Instant, within: Duration) -> bool {
        self.0.take().is_some_and(|(at, _)| now.duration_since(at) <= within)
    }
}

/// The time the person's own system gives a double click.
pub fn double_click_time() -> Duration {
    #[cfg(windows)]
    // SAFETY: takes nothing and returns a number.
    let time = Duration::from_millis(u64::from(unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() }));
    #[cfg(target_os = "macos")]
    let time = crate::mac::double_click_time();
    #[cfg(not(any(windows, target_os = "macos")))]
    let time = Duration::from_millis(400);
    time.clamp(Duration::from_millis(100), Duration::from_secs(5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_says_whether_this_computer_can_be_reached() {
        let line = |kind| status(&Standing { kind, ..Standing::default() });
        assert_eq!(line(Kind::Starting), "Starting");
        assert_eq!(line(Kind::NotAdded), "This computer is not added yet");
        assert_eq!(line(Kind::NotConnected), "Not connected to your server");
        assert_eq!(line(Kind::Connected), "This computer can be reached");
        assert_eq!(line(Kind::ServiceStopped), "The Remvanta service is not running");
        for kind in [Kind::Connected, Kind::NotConnected, Kind::NotAdded] {
            let now = Standing { kind, connected: vec!["Chrome".into()], ..Standing::default() };
            assert_eq!(status(&now), "Someone is connected to this computer");
        }
    }

    #[test]
    fn a_double_click_is_two_quick_ones_with_the_same_button() {
        let (start, within) = (Instant::now(), Duration::from_millis(400));
        let at = |ms| start + Duration::from_millis(ms);
        let mut clicks = Clicks::default();
        assert_eq!(clicks.click(false, at(0), within), Click::Panel);
        assert_eq!(clicks.click(false, at(300), within), Click::Window);
        // A third one starts again.
        assert_eq!(clicks.click(false, at(500), within), Click::Panel);
        assert_eq!(clicks.click(false, at(1000), within), Click::Panel);
        assert_eq!(clicks.click(true, at(1100), within), Click::Panel);
        assert_eq!(clicks.click(true, at(1200), within), Click::Window);
        // The panel took a second to come: the next click still belongs to the first.
        assert_eq!(clicks.click(false, at(2000), within), Click::Panel);
        clicks.done(at(3000));
        assert_eq!(clicks.click(false, at(3200), within), Click::Window);
        // One that lands on the panel.
        assert_eq!(clicks.click(false, at(4000), within), Click::Panel);
        assert!(clicks.second(at(4200), within));
        assert!(!clicks.second(at(4210), within));
    }

    #[test]
    fn the_short_menu_has_every_way_out() {
        let ids: Vec<_> = entries("Starting", "Remvanta").into_iter().map(|entry| entry.id).collect();
        assert_eq!(ids, [STATUS, "", "open", "web", "settings", "", "quit"]);
    }
}
