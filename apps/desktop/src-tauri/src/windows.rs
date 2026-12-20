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

pub fn main(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        return window.set_focus();
    }
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title(paths::app_name(paths::DEV))
        .inner_size(980.0, 680.0)
        .min_inner_size(720.0, 520.0)
        .build()?;
    // Closing the window does not stop the app: this computer stays reachable. The tray's
    // menu, or starting the app again, brings the window back.
    let hidden = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = hidden.hide();
        }
    });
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
        }
    });
    Ok(())
}
