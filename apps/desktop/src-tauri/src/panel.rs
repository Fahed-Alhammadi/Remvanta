//! The panel beside the icon in the menu bar or the tray: how this computer stands, its switches, and the way to the
//! window. Both mouse buttons open it, a double click opens the window (`tray.rs`). The page is
//! `src/windows/panel.tsx`. It is made at the first click and then only hidden and shown.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Position, Rect, Size, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;

use crate::shell::Shell;
use crate::tray::{self, Clicks};
use crate::{hooks, links, windows};

pub const LABEL: &str = "panel";
const WIDTH: f64 = 360.0;
const LOWEST: f64 = 120.0;
const HIGHEST: f64 = 640.0;

/// A place on the screen in physical pixels: x, y, width, height.
type Place = (f64, f64, f64, f64);

#[derive(Default)]
pub struct Panel {
    state: Mutex<State>,
    clicks: Mutex<Clicks>,
    /// The page the main window is to show when it comes.
    page: Mutex<String>,
}

#[derive(Default)]
struct State {
    /// Where the icon was at the last click.
    icon: Option<Place>,
    hidden_at: Option<Instant>,
    /// What the page needs, in its own pixels. None until it has said so once: then nothing is shown yet.
    height: Option<f64>,
    /// It is to be seen as soon as the page has said its height.
    wanted: bool,
    /// It is being made.
    making: bool,
}

fn physical(rect: &Rect) -> Place {
    let (x, y) = match rect.position {
        Position::Physical(at) => (f64::from(at.x), f64::from(at.y)),
        Position::Logical(at) => (at.x, at.y),
    };
    let (width, height) = match rect.size {
        Size::Physical(size) => (f64::from(size.width), f64::from(size.height)),
        Size::Logical(size) => (size.width, size.height),
    };
    (x, y, width, height)
}

fn change<T>(app: &AppHandle, with: impl FnOnce(&mut State) -> T) -> Option<T> {
    // Never held while a window is changed: that can call back into here on the same thread.
    app.try_state::<Panel>().and_then(|panel| panel.state.lock().ok().map(|mut state| with(&mut state)))
}

/// A click on the icon, once the button is let go. `icon` is where it is, if the system says so.
pub fn clicked(app: &AppHandle, right: bool, icon: Option<&Rect>) {
    let Some(panel) = app.try_state::<Panel>() else { return };
    let what = panel.clicks.lock().map(|mut clicks| clicks.click(right, Instant::now(), tray::double_click_time()));
    match what {
        Ok(tray::Click::Panel) => {
            if let Some(icon) = icon {
                change(app, |state| state.icon = Some(physical(icon)));
            }
            toggle(app);
            if let Ok(mut clicks) = panel.clicks.lock() {
                clicks.done(Instant::now());
            }
        }
        Ok(tray::Click::Window) => {
            hide(app);
            let _ = windows::main(app);
        }
        Err(_) => {}
    }
}

fn toggle(app: &AppHandle) {
    if app.get_webview_window(LABEL).is_some_and(|window| window.is_visible().unwrap_or(false)) {
        hide(app);
        give_focus_back();
        return;
    }
    // The press on the icon took the focus away and so hid it: that click is not one to open it again.
    if change(app, |state| state.hidden_at.is_some_and(|at| at.elapsed() < Duration::from_millis(250))) == Some(true) {
        return;
    }
    show(app);
}

pub fn show(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    crate::mac::remember_front();
    if let Some(window) = app.get_webview_window(LABEL) {
        if change(app, |state| {
            state.wanted = state.height.is_none();
            state.wanted
        }) == Some(false)
        {
            appear(app, &window);
        }
        return;
    }
    if change(app, |state| {
        state.wanted = true;
        std::mem::replace(&mut state.making, true)
    }) != Some(false)
    {
        return;
    }
    // Not on the thread that handles the click: on Windows a web view made there can wait for itself.
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(error) = make(&app) {
            remvanta_engine::note(&format!("the panel could not be made: {error}"));
            // Its window does as much.
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || drop(windows::main(&handle)));
        }
        change(&app, |state| state.making = false);
    });
}

fn appear(app: &AppHandle, window: &WebviewWindow) {
    let _ = app.emit_to(LABEL, "panel_shown", ());
    place(app, window);
    let _ = window.show();
    let _ = window.set_focus();
}

fn make(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        // Not the app's name: tests, and people who list windows, tell the two apart by it.
        .title("Remvanta menu")
        .inner_size(WIDTH, 300.0)
        .decorations(false)
        // GTK never makes a window smaller again that may not be resized. It has no edge to take hold of.
        .resizable(cfg!(target_os = "linux"))
        .maximizable(false)
        .minimizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .shadow(true)
        .visible(false)
        .build()?;
    #[cfg(target_os = "macos")]
    {
        let round = window.clone();
        let _ = app.run_on_main_thread(move || crate::mac::round_panel(&round));
    }
    let stays = hooks::dev_option("PANEL_STAY").is_some();
    let (handle, me) = (app.clone(), window.clone());
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(false) if !stays && me.is_visible().unwrap_or(false) => hide(&handle),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(&handle);
        }
        _ => {}
    });
    Ok(())
}

pub fn hide(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.hide();
    }
    change(app, |state| {
        state.hidden_at = Some(Instant::now());
        // Still loading, and a double click asked for the window instead: it stays away.
        state.wanted = false;
    });
}

/// After it was closed by hand the app that was in front before is in front again. Only a Mac needs that.
fn give_focus_back() {
    #[cfg(target_os = "macos")]
    crate::mac::front_again();
}

fn place(app: &AppHandle, window: &WebviewWindow) {
    let Some((icon, height)) = change(app, |state| (state.icon, state.height.unwrap_or(300.0))) else { return };
    let Some(monitor) = screen(app, icon) else {
        let _ = window.set_size(tauri::LogicalSize::new(WIDTH, height));
        return;
    };
    let (scale, work) = (monitor.scale_factor(), monitor.work_area());
    let area = (f64::from(work.position.x), f64::from(work.position.y), f64::from(work.size.width), f64::from(work.size.height));
    let (x, y, width, height) = position(icon, area, scale, height);
    // A Mac divides by the scale of the screen the window is on now, which may be another one: it gets its own units.
    #[cfg(target_os = "macos")]
    {
        let _ = window.set_size(tauri::LogicalSize::new(width / scale, height / scale));
        let _ = window.set_position(tauri::LogicalPosition::new(x / scale, y / scale));
    }
    // Windows gives a window another size when it comes to a screen with another scale: the place first, then the size.
    #[cfg(not(target_os = "macos"))]
    {
        let at = tauri::PhysicalPosition::new(x.round() as i32, y.round() as i32);
        let _ = window.set_position(at);
        let _ = window.set_size(tauri::PhysicalSize::new(width.round() as u32, height.round() as u32));
        let _ = window.set_position(at);
    }
}

/// The screen the icon is on.
fn screen(app: &AppHandle, icon: Option<Place>) -> Option<tauri::Monitor> {
    let first = app.primary_monitor().ok().flatten();
    let (x, y, width, height) = icon?;
    // A Mac says where the icon is in the pixels of its own screen, and looks for a screen in points. The pointer is on the icon.
    #[cfg(target_os = "macos")]
    let at = {
        let _ = (x, y, width, height);
        let scale = first.as_ref().map_or(1.0, |monitor| monitor.scale_factor());
        app.cursor_position().ok().map(|at| (at.x / scale, at.y / scale))
    };
    #[cfg(not(target_os = "macos"))]
    let at = Some((x + width / 2.0, y + height / 2.0));
    at.and_then(|(x, y)| app.monitor_from_point(x, y).ok().flatten()).or(first)
}

/// Where the panel goes, beside an icon that can be at any edge. `area` is the screen without bars.
fn position(icon: Option<Place>, area: Place, scale: f64, height: f64) -> Place {
    let (left, top, wide, high) = area;
    let px = |points: f64| points * scale;
    let width = px(WIDTH);
    let height = px(height).min(high - px(16.0));
    // In the corner over a bar at the bottom, when nothing else is known.
    let (mut x, mut y) = (left + wide - width - px(12.0), top + high - height - px(12.0));
    if let Some((ix, iy, iw, ih)) = icon.filter(|icon| icon.2 > 0.0 && icon.3 > 0.0) {
        x = ix + iw / 2.0 - width / 2.0;
        if iy + ih <= top + 1.0 {
            y = top + px(8.0);
        } else if ix + iw <= left + 1.0 {
            (x, y) = (left + px(12.0), iy + ih - height);
        } else if ix >= left + wide - 1.0 {
            (x, y) = (left + wide - width - px(12.0), iy + ih - height);
        }
    }
    let within = |at: f64, from: f64, to: f64| at.min(to.max(from)).max(from);
    x = within(x, left + px(8.0), left + wide - width - px(8.0));
    y = within(y, top + px(8.0), top + high - height - px(8.0));
    (x, y, width, height)
}

/// Opens the main window with one of its pages.
pub fn main_page(app: &AppHandle, page: &str) {
    if let Some(panel) = app.try_state::<Panel>()
        && let Ok(mut wanted) = panel.page.lock()
    {
        *wanted = page.to_owned();
    }
    let _ = windows::main(app);
    let _ = app.emit_to("main", "page_wanted", ());
}

/// Opens the server's web page in the person's browser. The address is the one this computer has, never one from a page.
pub fn web_page(app: &AppHandle) -> Result<(), String> {
    let address = links::server_page(&app.state::<Shell>().standing().server).ok_or("This computer is on no server.")?;
    app.opener().open_url(address, None::<&str>).map_err(|error| error.to_string())
}

fn only_the_panel(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == LABEL { Ok(()) } else { Err("not allowed here".into()) }
}

/// What the page needs. The first time it is said, the panel can be seen.
#[tauri::command]
pub async fn panel_height(app: AppHandle, window: WebviewWindow, height: f64) -> Result<(), String> {
    only_the_panel(&window)?;
    if !height.is_finite() {
        return Err("no height".into());
    }
    let wanted = change(&app, |state| {
        state.height = Some(height.ceil().clamp(LOWEST, HIGHEST));
        std::mem::take(&mut state.wanted)
    });
    if wanted == Some(true) {
        appear(&app, &window);
    } else if window.is_visible().unwrap_or(false) {
        place(&app, &window);
    }
    Ok(())
}

/// The panel's ways out of itself, by name.
#[tauri::command]
pub async fn panel_do(app: AppHandle, window: WebviewWindow, what: String) -> Result<(), String> {
    only_the_panel(&window)?;
    match what.as_str() {
        "hide" => {
            hide(&app);
            give_focus_back();
        }
        "open" => {
            hide(&app);
            windows::main(&app).map_err(|error| error.to_string())?;
        }
        "settings" => {
            hide(&app);
            main_page(&app, "settings");
        }
        "web" => {
            hide(&app);
            web_page(&app)?;
        }
        // A click that landed here because the panel came up over the icon. The second one of a double click means the window.
        "second" => {
            let second = app
                .try_state::<Panel>()
                .is_some_and(|panel| panel.clicks.lock().is_ok_and(|mut clicks| clicks.second(Instant::now(), tray::double_click_time())));
            if second {
                hide(&app);
                windows::main(&app).map_err(|error| error.to_string())?;
            }
        }
        _ => return Err("no such word".into()),
    }
    Ok(())
}

/// The page somebody asked the main window for, once.
#[tauri::command]
pub fn wanted_page(app: AppHandle) -> String {
    app.try_state::<Panel>().and_then(|panel| panel.page.lock().ok().map(|mut page| std::mem::take(&mut *page))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen with a bar of 40 at the bottom.
    const AREA: Place = (0.0, 0.0, 1920.0, 1040.0);

    #[test]
    fn it_stands_over_an_icon_at_the_bottom() {
        assert_eq!(position(Some((1500.0, 1048.0, 24.0, 24.0)), AREA, 1.0, 400.0), (1512.0 - 180.0, 1040.0 - 400.0 - 12.0, 360.0, 400.0));
        // Near the corner it stays on the screen, in the screen's own scale.
        assert_eq!(
            position(Some((1900.0, 1048.0, 20.0, 20.0)), AREA, 1.5, 300.0),
            (1920.0 - 540.0 - 12.0, 1040.0 - 450.0 - 18.0, 540.0, 450.0)
        );
    }

    #[test]
    fn it_follows_a_bar_at_any_edge() {
        // The menu bar of a Mac, on a second screen to the left.
        let (x, y, ..) = position(Some((-600.0, 0.0, 30.0, 24.0)), (-1920.0, 25.0, 1920.0, 1055.0), 1.0, 300.0);
        assert_eq!((x, y), (-585.0 - 180.0, 33.0));
        let (x, y, ..) = position(Some((18.0, 900.0, 24.0, 24.0)), (60.0, 0.0, 1860.0, 1080.0), 1.0, 300.0);
        assert_eq!((x, y), (72.0, 624.0));
        let (x, y, ..) = position(Some((1880.0, 900.0, 24.0, 24.0)), (0.0, 0.0, 1860.0, 1080.0), 1.0, 300.0);
        assert_eq!((x, y), (1860.0 - 360.0 - 12.0, 624.0));
    }

    #[test]
    fn it_never_is_larger_than_the_screen_and_knows_a_corner_without_an_icon() {
        assert_eq!(position(None, AREA, 1.0, 300.0), (1920.0 - 372.0, 1040.0 - 312.0, 360.0, 300.0));
        let (_, y, _, height) = position(None, (0.0, 0.0, 800.0, 400.0), 1.0, 640.0);
        assert_eq!((y, height), (8.0, 384.0));
    }
}
