//! The panel beside the icon in the menu bar or the tray: how this computer stands, its switches, and the way to the
//! window. Both mouse buttons open it, a double click opens the window (`tray.rs`). The page is
//! `src/windows/panel.tsx`. It is made once and then only hidden and shown.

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

/// A screen: its scale, and the part of it without bars.
#[derive(Clone, Copy)]
struct Screen {
    scale: f64,
    area: Place,
}

#[derive(Default)]
pub struct Panel {
    state: Mutex<State>,
    clicks: Mutex<Clicks>,
    /// The page the main window is to show when it comes.
    page: Mutex<String>,
}

#[derive(Default)]
struct State {
    /// Where the icon was at the last click, and the screen it is on. Kept until the next click: the pointer moves on.
    icon: Option<Place>,
    screen: Option<Screen>,
    /// How much larger the page is than the window's own units: Windows' text size does that. 0 until it is known.
    zoom: f64,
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

/// A click on the icon, once the button is let go. `icon` is where it is, if the system says so, `at` when it was.
pub fn clicked(app: &AppHandle, right: bool, icon: Option<&Rect>, at: Instant) {
    let Some(panel) = app.try_state::<Panel>() else { return };
    // While the page still loads everything waits, clicks too: a second one is a double click however late it comes.
    let loads = change(app, |state| state.wanted) == Some(true);
    let within = if loads { Duration::from_secs(10) } else { tray::double_click_time() };
    let what = panel.clicks.lock().map(|mut clicks| clicks.click(right, at, within));
    match what {
        Ok(tray::Click::Panel) => {
            let icon = icon.map(physical);
            let screen = screen(app, icon);
            change(app, |state| {
                state.icon = icon.or(state.icon);
                state.screen = screen;
            });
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
    change(app, |state| state.wanted = true);
    build(app);
}

/// Makes the panel, hidden, a moment after the start: on Windows the first web view can take seconds, and nobody should
/// wait for a click. A Mac has it at once, and an icon with a menu never needs it.
pub fn prepare(app: &AppHandle) {
    let wanted = match app.try_state::<tray::Tray>() {
        #[cfg(target_os = "linux")]
        Some(tray) => matches!(&*tray, tray::Tray::Own(own) if own.has_panel()),
        #[cfg(not(target_os = "linux"))]
        Some(_) => cfg!(windows),
        None => false,
    };
    if wanted {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            build(&app);
        });
    }
}

fn build(app: &AppHandle) {
    let there = app.get_webview_window(LABEL).is_some();
    if there || change(app, |state| std::mem::replace(&mut state.making, true)) != Some(false) {
        return;
    }
    // Not on the thread that handles the click: on Windows a web view made there can wait for itself.
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(error) = make(&app) {
            remvanta_engine::note(&format!("the panel could not be made: {error}"));
            // Its window does as much.
            if change(&app, |state| std::mem::take(&mut state.wanted)) == Some(true) {
                let handle = app.clone();
                let _ = app.run_on_main_thread(move || drop(windows::main(&handle)));
            }
        }
        change(&app, |state| state.making = false);
    });
}

fn appear(app: &AppHandle, window: &WebviewWindow) {
    let _ = app.emit_to(LABEL, "panel_shown", ());
    place(app, window);
    let _ = window.show();
    let _ = window.set_focus();
    // GTK shows a window a little later, and until then leaves out the wish for the keyboard. Without it neither Escape
    // nor a click outside would close the panel.
    #[cfg(target_os = "linux")]
    {
        let window = window.clone();
        std::thread::spawn(move || {
            for wait in [60, 200] {
                std::thread::sleep(Duration::from_millis(wait));
                if window.is_visible().unwrap_or(false) && !window.is_focused().unwrap_or(true) {
                    let _ = window.set_focus();
                }
            }
        });
    }
}

fn make(app: &AppHandle) -> tauri::Result<()> {
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        // Not the app's name: tests, and people who list windows, tell the two apart by it.
        .title("Remvanta menu")
        .inner_size(WIDTH, 300.0)
        .decorations(false)
        // GTK never makes a window smaller again that may not be resized. `size` keeps its edges from being dragged.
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
    // Windows 11 rounds a window without a frame only when asked. Older ones refuse, and it stays square.
    #[cfg(windows)]
    if let Ok(handle) = window.hwnd() {
        use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
        let round = DWMWCP_ROUND;
        // SAFETY: a window of this app, and a value that lives through the call with its own size.
        unsafe {
            DwmSetWindowAttribute(
                handle.0 as _,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&raw const round).cast(),
                size_of_val(&round) as u32,
            )
        };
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
    let Some((icon, at, height, zoom)) =
        change(app, |state| (state.icon, state.screen, state.height.unwrap_or(300.0), state.zoom.max(1.0)))
    else {
        return;
    };
    let Some(Screen { scale, area }) = at.or_else(|| screen(app, None)) else {
        let _ = window.set_size(tauri::LogicalSize::new(WIDTH * zoom, height * zoom));
        return;
    };
    let (x, y, width, height) = position(icon, area, scale, (WIDTH * zoom, height * zoom));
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
        let size = tauri::PhysicalSize::new(width.round() as u32, height.round() as u32);
        let _ = window.set_position(at);
        if cfg!(target_os = "linux") {
            let _ = window.set_min_size(None::<tauri::PhysicalSize<u32>>);
            let _ = window.set_max_size(Some(size));
            let _ = window.set_size(size);
            let _ = window.set_min_size(Some(size));
        } else {
            let _ = window.set_size(size);
        }
        let _ = window.set_position(at);
    }
}

/// The screen the icon is on, else the first one.
fn screen(app: &AppHandle, icon: Option<Place>) -> Option<Screen> {
    let first = app.primary_monitor().ok().flatten();
    // A Mac says where the icon is in the pixels of its own screen, and looks for a screen in points. The pointer is on the icon.
    #[cfg(target_os = "macos")]
    let monitor = icon.and_then(|_| {
        let scale = first.as_ref().map_or(1.0, |monitor| monitor.scale_factor());
        let at = app.cursor_position().ok()?;
        app.monitor_from_point(at.x / scale, at.y / scale).ok().flatten()
    });
    // Looked up by hand: GTK would want the point in units of its own.
    #[cfg(not(target_os = "macos"))]
    let monitor = icon.and_then(|(x, y, width, height)| {
        let (x, y) = (x + width / 2.0, y + height / 2.0);
        app.available_monitors().ok()?.into_iter().find(|monitor| {
            let (left, top) = (f64::from(monitor.position().x), f64::from(monitor.position().y));
            (left..left + f64::from(monitor.size().width)).contains(&x) && (top..top + f64::from(monitor.size().height)).contains(&y)
        })
    });
    let monitor = monitor.or(first)?;
    let work = monitor.work_area();
    let area = (f64::from(work.position.x), f64::from(work.position.y), f64::from(work.size.width), f64::from(work.size.height));
    Some(Screen { scale: monitor.scale_factor(), area })
}

/// Where the panel of this `size` goes, beside an icon that can be at any edge. `area` is the screen without bars, but
/// a bar that hides itself is not left out of it.
fn position(icon: Option<Place>, area: Place, scale: f64, size: (f64, f64)) -> Place {
    let (left, top, wide, high) = area;
    let (right, bottom) = (left + wide, top + high);
    let px = |points: f64| points * scale;
    let width = px(size.0).min(wide - px(16.0));
    let height = px(size.1).min(high - px(16.0));
    // In the corner over a bar at the bottom, when nothing else is known.
    let (mut x, mut y) = (right - width - px(12.0), bottom - height - px(12.0));
    if let Some((ix, iy, iw, ih)) = icon.filter(|icon| icon.2 > 0.0 && icon.3 > 0.0) {
        let (cx, cy) = (ix + iw / 2.0, iy + ih / 2.0);
        // The middle of an icon so close to an edge is in a bar. Windows shows some in a small window over its bar.
        let bar = px(30.0);
        x = cx - width / 2.0;
        if cy < top + bar || cfg!(target_os = "macos") {
            y = top.max(iy + ih) + px(8.0);
        } else if cy > bottom - bar {
            y = bottom.min(iy) - height - px(12.0);
        } else if cx < left + bar {
            (x, y) = (left.max(ix + iw) + px(12.0), iy + ih - height);
        } else if cx > right - bar {
            (x, y) = (right.min(ix) - width - px(12.0), iy + ih - height);
        }
    }
    let within = |at: f64, from: f64, to: f64| at.min(to.max(from)).max(from);
    x = within(x, left + px(8.0), right - width - px(8.0));
    y = within(y, top + px(8.0), bottom - height - px(8.0));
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
/// Without one the window comes instead, and says how this computer stands.
pub fn web_page(app: &AppHandle) {
    let address = links::server_page(&app.state::<Shell>().standing().server);
    if !address.is_some_and(|address| app.opener().open_url(address, None::<&str>).is_ok()) {
        let _ = windows::main(app);
    }
}

fn only_the_panel(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == LABEL { Ok(()) } else { Err("not allowed here".into()) }
}

/// What the page needs, in its own pixels, and how many of the screen one of them is. The first time it is said, the
/// panel can be seen. Not `async`: so it runs where the clicks are handled, and one report never overtakes another. The
/// second click of a double click, which wants the window instead, is either done or still to come.
#[tauri::command]
pub fn panel_height(app: AppHandle, window: WebviewWindow, height: f64, ratio: f64) -> Result<(), String> {
    only_the_panel(&window)?;
    if !height.is_finite() || !ratio.is_finite() {
        return Err("no height".into());
    }
    let zoom = zoom(ratio, window.scale_factor().map_err(|error| error.to_string())?);
    let wanted = change(&app, |state| {
        state.height = Some(height.ceil().clamp(LOWEST, HIGHEST));
        state.zoom = zoom;
        std::mem::take(&mut state.wanted)
    });
    if wanted == Some(true) {
        appear(&app, &window);
    } else if window.is_visible().unwrap_or(false) {
        place(&app, &window);
    }
    Ok(())
}

/// Only Windows' text size makes the page larger than its window. Elsewhere a difference is the scale of the screen the
/// panel just came from.
fn zoom(ratio: f64, scale: f64) -> f64 {
    let zoom = ratio / scale;
    if cfg!(windows) && (1.02..=2.5).contains(&zoom) { zoom } else { 1.0 }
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
            web_page(&app);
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn it_stands_over_an_icon_at_the_bottom() {
        assert_eq!(
            position(Some((1500.0, 1048.0, 24.0, 24.0)), AREA, 1.0, (360.0, 400.0)),
            (1512.0 - 180.0, 1040.0 - 400.0 - 12.0, 360.0, 400.0)
        );
        // Near the corner it stays on the screen, in the screen's own scale.
        let near = position(Some((1900.0, 1048.0, 20.0, 20.0)), AREA, 1.5, (360.0, 300.0));
        assert_eq!(near, (1920.0 - 540.0 - 12.0, 1040.0 - 450.0 - 18.0, 540.0, 450.0));
        // A bar that hides itself is part of the area: the panel does not cover the icon.
        let (_, y, ..) = position(Some((1500.0, 1010.0, 24.0, 24.0)), AREA, 1.0, (360.0, 400.0));
        assert_eq!(y, 1010.0 - 400.0 - 12.0);
        // Behind the arrow of Windows' bar: that window closes, and the panel stands on the bar.
        let (_, y, ..) = position(Some((1500.0, 983.0, 40.0, 40.0)), AREA, 1.0, (360.0, 400.0));
        assert_eq!(y, 1040.0 - 400.0 - 12.0);
    }

    #[test]
    fn it_hangs_under_a_bar_at_the_top() {
        // The menu bar of a Mac, on a second screen to the left.
        let (x, y, ..) = position(Some((-600.0, 0.0, 30.0, 24.0)), (-1920.0, 25.0, 1920.0, 1055.0), 1.0, (360.0, 300.0));
        assert_eq!((x, y), (-585.0 - 180.0, 33.0));
        // One that hides itself.
        let (_, y, ..) = position(Some((600.0, 0.0, 30.0, 24.0)), (0.0, 0.0, 1920.0, 1080.0), 1.0, (360.0, 300.0));
        assert_eq!(y, 32.0);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn it_stands_beside_a_bar_at_the_side() {
        let (x, y, ..) = position(Some((18.0, 900.0, 24.0, 24.0)), (60.0, 0.0, 1860.0, 1080.0), 1.0, (360.0, 300.0));
        assert_eq!((x, y), (72.0, 624.0));
        let (x, y, ..) = position(Some((1880.0, 900.0, 24.0, 24.0)), (0.0, 0.0, 1860.0, 1080.0), 1.0, (360.0, 300.0));
        assert_eq!((x, y), (1860.0 - 360.0 - 12.0, 624.0));
    }

    #[test]
    fn only_the_text_size_of_windows_makes_it_larger() {
        assert_eq!(zoom(3.0, 2.0), if cfg!(windows) { 1.5 } else { 1.0 });
        assert_eq!((zoom(1.0, 2.0), zoom(1.25, 1.25), zoom(9.0, 1.0), zoom(1.0, 0.0)), (1.0, 1.0, 1.0, 1.0));
    }

    #[test]
    fn it_never_is_larger_than_the_screen_and_knows_a_corner_without_an_icon() {
        assert_eq!(position(None, AREA, 1.0, (360.0, 300.0)), (1920.0 - 372.0, 1040.0 - 312.0, 360.0, 300.0));
        let (_, y, _, height) = position(None, (0.0, 0.0, 800.0, 400.0), 1.0, (360.0, 640.0));
        assert_eq!((y, height), (8.0, 384.0));
    }
}
