//! The app's windows: the main one, one question window for each request, and the banner
//! that stays on screen while this computer is shared.

use remvanta_engine::Command;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::frames::Frames;
use crate::paths;
use crate::pipe::Pipe;
use crate::track::Action;

pub const BANNER: &str = "banner";

pub fn question_label(session_id: &str) -> String {
    format!("allow-{session_id}")
}

/// Whether the Mac's Dock shows the app's icon: only while a window a person works in is
/// on screen (the main one, or another computer's screen). Closed to the menu bar, the app
/// leaves the Dock. With no menu bar icon the Dock icon is the only sign of the app, so it stays.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn dock_wanted(windows: &[(String, bool)], tray: bool) -> bool {
    !tray || windows.iter().any(|(label, visible)| *visible && (label == "main" || label.starts_with("session-")))
}

/// Puts the Mac's Dock icon as `dock_wanted` says. `gone` is a window that is closing and
/// is still listed. Other systems have no Dock.
pub fn dock(app: &AppHandle, gone: Option<&str>) {
    #[cfg(target_os = "macos")]
    {
        let windows: Vec<(String, bool)> = app
            .webview_windows()
            .into_iter()
            .filter(|(label, _)| Some(label.as_str()) != gone)
            .map(|(label, window)| (label, window.is_visible().unwrap_or(false)))
            .collect();
        let _ = app.set_dock_visibility(dock_wanted(&windows, app.try_state::<crate::tray::Tray>().is_some()));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, gone);
}

pub fn main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        dock(app, None);
        return window.set_focus();
    }
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(paths::app_name(paths::DEV))
        .inner_size(980.0, 680.0)
        .min_inner_size(720.0, 520.0)
        .build()?;
    // Closing the window does not stop the app: this computer stays reachable. The tray's
    // menu, or starting the app again, brings the window back.
    let (hidden, handle) = (window.clone(), app.clone());
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hidden.hide();
            dock(&handle, None);
        }
    });
    dock(app, None);
    Ok(())
}

/// Does what the tracker asks. A window that is already as asked is left alone.
pub fn perform(app: &AppHandle, actions: Vec<Action>) {
    for action in actions {
        let done = match action {
            Action::OpenQuestion(id) => question(app, &id),
            Action::CloseQuestion(id) => close(app, &question_label(&id)),
            Action::ShowBanner => banner(app),
            Action::HideBanner => close(app, BANNER),
            Action::OpenSession(id, peer) => session(app, &id, &peer),
        };
        if let Err(error) = done {
            remvanta_engine::note(&format!("a window could not be changed: {error}"));
        }
    }
}

fn close(app: &AppHandle, label: &str) -> tauri::Result<()> {
    match app.get_webview_window(label) {
        Some(window) => window.destroy(),
        None => Ok(()),
    }
}

/// The question is asked in a window of its own, in front of everything, so the person at
/// this computer sees it whatever they are doing.
fn question(app: &AppHandle, session_id: &str) -> tauri::Result<()> {
    let label = question_label(session_id);
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title("Connection request")
        .inner_size(460.0, 470.0)
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .always_on_top(true)
        .center()
        .focused(true)
        .build()?;
    Ok(())
}

/// The banner stays on top at the top of the screen for as long as someone is connected.
fn banner(app: &AppHandle) -> tauri::Result<()> {
    if app.get_webview_window(BANNER).is_some() {
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, BANNER, WebviewUrl::App("index.html".into()))
        .title("Remvanta sharing banner")
        .inner_size(520.0, 64.0)
        .resizable(false)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .closable(false)
        .focused(false)
        .visible_on_all_workspaces(true)
        .build()?;
    // Should it go away while someone is still connected, it comes back.
    let handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            let owed = handle.state::<Pipe>().banner_gone();
            if !owed.is_empty() {
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || perform(&app, owed));
            }
        }
    });
    // Top middle of the screen it opened on.
    if let Some(monitor) = window.current_monitor()? {
        let scale = monitor.scale_factor();
        let width = monitor.size().width as f64 / scale;
        let left = monitor.position().x as f64 / scale + (width - 520.0) / 2.0;
        window.set_position(tauri::LogicalPosition::new(left, monitor.position().y as f64 / scale + 12.0))?;
    }
    Ok(())
}

pub fn session_label(session_id: &str) -> String {
    format!("session-{session_id}")
}

/// The other computer's screen, in a window of its own. Closing the window ends the session.
fn session(app: &AppHandle, session_id: &str, peer: &str) -> tauri::Result<()> {
    let label = session_label(session_id);
    if app.get_webview_window(&label).is_some() {
        return Ok(());
    }
    let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::App("index.html".into()))
        .title(if peer.is_empty() { "Remote computer" } else { peer })
        .inner_size(1100.0, 720.0)
        .min_inner_size(520.0, 360.0)
        .build()?;
    let (handle, id) = (app.clone(), session_id.to_owned());
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            handle.state::<Frames>().close(&id);
            let pipe = handle.state::<Pipe>();
            pipe.closed(&id);
            if let Ok(session_id) = id.parse() {
                // Ending a session that has already ended does nothing.
                pipe.send(Command::End { session_id });
            }
            dock(&handle, Some(&session_label(&id)));
        }
    });
    dock(app, None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(list: &[(&str, bool)]) -> Vec<(String, bool)> {
        list.iter().map(|(label, visible)| (label.to_string(), *visible)).collect()
    }

    #[test]
    fn the_dock_icon_goes_when_the_window_is_closed_to_the_menu_bar() {
        assert!(dock_wanted(&windows(&[("main", true)]), true));
        assert!(!dock_wanted(&windows(&[("main", false)]), true));
        assert!(!dock_wanted(&[], true));
    }

    #[test]
    fn another_computers_screen_keeps_the_dock_icon() {
        assert!(dock_wanted(&windows(&[("main", false), ("session-1", true)]), true));
    }

    #[test]
    fn the_banner_and_a_question_do_not_bring_the_dock_icon() {
        assert!(!dock_wanted(&windows(&[("main", false), ("banner", true), ("allow-1", true)]), true));
    }

    #[test]
    fn with_no_menu_bar_icon_the_dock_icon_stays() {
        assert!(dock_wanted(&windows(&[("main", false)]), false));
    }
}
