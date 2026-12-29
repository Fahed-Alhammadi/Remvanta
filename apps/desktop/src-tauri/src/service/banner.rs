//! The banner of the system service's helper: a strip at the top of the screen while
//! someone is connected. It is drawn on whichever screen Windows shows (the desktop, the
//! lock screen, the sign-in screen), so a person who walks up to the PC always sees it, and
//! a click on it ends the connection. Plain Windows drawing: no web page runs as the system.

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    EndPaint, FillRect, InvalidateRect, PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop, UOI_NAME,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetSystemMetrics, HWND_TOPMOST, MSG, PM_REMOVE,
    PeekMessageW, RegisterClassW, SM_CXSCREEN, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    ShowWindow, TranslateMessage, WM_LBUTTONUP, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// What the window draws, and whether it was clicked. Without a text the window is there and not shown. One banner per process.
static TEXT: Mutex<Option<String>> = Mutex::new(None);
static CLICKED: AtomicBool = AtomicBool::new(false);

/// The helper's handle on its banner.
#[derive(Clone, Default)]
pub struct Banner {
    wanted: Arc<Mutex<Option<String>>>,
    unseen: Arc<AtomicBool>,
}

impl Banner {
    /// Starts the thread that keeps the banner on the screen that is shown.
    pub fn start() -> Banner {
        let banner = Banner::default();
        let (wanted, unseen) = (banner.wanted.clone(), banner.unseen.clone());
        std::thread::spawn(move || keep(&wanted, &unseen));
        banner
    }

    /// The text to show, or None to take the banner away.
    pub fn show(&self, text: Option<String>) {
        if let Ok(mut wanted) = self.wanted.lock() {
            *wanted = text;
        }
    }

    /// Whether a person clicked the banner since this was last asked.
    pub fn clicked(&self) -> bool {
        CLICKED.swap(false, Ordering::SeqCst)
    }

    /// Whether the banner can stand nowhere, for too long now. It stays so until it could stand again.
    pub fn unseen(&self) -> bool {
        self.unseen.load(Ordering::SeqCst)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The name of the desktop Windows shows now: "Default" for a signed-in person's own,
/// "Winlogon" for the lock, sign-in and Ctrl+Alt+Del screens. Empty when it cannot be read.
pub fn desktop_on_screen() -> String {
    Desktop::on_screen().and_then(|desktop| desktop.name()).map_or_else(String::new, |name| String::from_utf16_lossy(&name))
}

/// A desktop of Windows, open until this is dropped.
struct Desktop(HDESK);

// SAFETY: the handle belongs to the process, not to the thread that opened it.
unsafe impl Send for Desktop {}
// SAFETY: as above, and nothing here changes it.
unsafe impl Sync for Desktop {}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: this is the only owner. Windows refuses while a thread is still on the desktop.
        unsafe { CloseDesktop(self.0) };
    }
}

impl Desktop {
    /// The one that is on screen. None: Windows gives none, and there is nowhere to show anything.
    fn on_screen() -> Option<Desktop> {
        /// Every right on the desktop (GENERIC_ALL).
        const ALL: u32 = 0x1000_0000;
        // SAFETY: the handle goes to the `Desktop`, which closes it.
        let desktop = unsafe { OpenInputDesktop(0, 0, ALL) };
        (!desktop.is_null()).then_some(Desktop(desktop))
    }

    /// Its name, as Windows keeps it: any program of a person can make a desktop, with a name of any length and of any
    /// signs, so it is compared as it is. None when Windows does not say it.
    fn name(&self) -> Option<Vec<u16>> {
        let mut bytes = 0u32;
        // SAFETY: with no buffer Windows only says how long the name is.
        unsafe { GetUserObjectInformationW(self.0, UOI_NAME, null_mut(), 0, &mut bytes) };
        let mut name = vec![0u16; (bytes as usize).div_ceil(2)];
        // SAFETY: the buffer is as long as the call is told.
        let read = unsafe { GetUserObjectInformationW(self.0, UOI_NAME, name.as_mut_ptr().cast(), (name.len() * 2) as u32, &mut bytes) };
        if read == 0 {
            return None;
        }
        name.truncate(bytes as usize / 2);
        // The length counts the zero at the end.
        name.pop_if(|last| *last == 0);
        Some(name)
    }
}

unsafe extern "system" fn window(handle: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    /// Remvanta's dark blue, and white (0x00BBGGRR).
    const BACK: COLORREF = 0x0050_2A14;
    const FRONT: COLORREF = 0x00FF_FFFF;
    match message {
        WM_PAINT => {
            // SAFETY: the usual painting of a window, inside its own message.
            unsafe {
                let mut paint: PAINTSTRUCT = std::mem::zeroed();
                let context = BeginPaint(handle, &mut paint);
                let mut area: RECT = std::mem::zeroed();
                GetClientRect(handle, &mut area);
                let brush = CreateSolidBrush(BACK);
                FillRect(context, &area, brush);
                DeleteObject(brush);
                let font = CreateFontW(-15, 0, 0, 0, 600, 0, 0, 0, 0, 0, 0, 5, 0, wide("Segoe UI").as_ptr());
                let before = SelectObject(context, font);
                SetBkMode(context, TRANSPARENT as i32);
                SetTextColor(context, FRONT);
                let mut text: Vec<u16> =
                    TEXT.lock().ok().and_then(|text| text.as_ref().map(|text| text.encode_utf16().collect())).unwrap_or_default();
                area.left += 12;
                area.right -= 12;
                DrawTextW(
                    context,
                    text.as_mut_ptr(),
                    text.len() as i32,
                    &mut area,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(context, before);
                DeleteObject(font);
                EndPaint(handle, &paint);
            }
            0
        }
        WM_LBUTTONUP => {
            CLICKED.store(true, Ordering::SeqCst);
            0
        }
        // SAFETY: every other message is Windows' own business.
        _ => unsafe { DefWindowProcW(handle, message, wparam, lparam) },
    }
}

/// The window, not shown yet.
fn make_window() -> HWND {
    const WIDTH: i32 = 640;
    const HEIGHT: i32 = 34;
    let class = wide("RemvantaServiceBanner");
    // SAFETY: the class and the window belong to this thread; registering the class a
    // second time fails harmlessly.
    unsafe {
        let module = GetModuleHandleW(null());
        let mut described: WNDCLASSW = std::mem::zeroed();
        described.lpfnWndProc = Some(window);
        described.hInstance = module;
        described.lpszClassName = class.as_ptr();
        RegisterClassW(&described);
        let left = (GetSystemMetrics(SM_CXSCREEN) - WIDTH).max(0) / 2;
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            wide("Remvanta sharing banner").as_ptr(),
            WS_POPUP,
            left,
            0,
            WIDTH,
            HEIGHT,
            null_mut(),
            null_mut(),
            module,
            null(),
        )
    }
}

/// The window that is on the desktop on screen now, with the thread it belongs to.
struct Shown {
    /// The desktop the window is on, and its name. Open for as long as the window's thread is on it.
    desktop: Arc<Desktop>,
    name: Option<Vec<u16>>,
    stop: Arc<AtomicBool>,
    /// The window is there.
    up: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Keeps one window with the wanted text on the desktop that is on screen. While no text is wanted there is none, except
/// after the banner stood nowhere: then a window that is not shown says when it could stand again.
///
/// Each window gets a thread of its own: Windows lets a thread on whose window somebody clicked change its desktop no
/// more, and no banner would come after that.
///
/// The desktop is opened once in each look, and the window goes to that very one: a program can switch between two
/// desktops so fast that a second question to Windows gives the other, and the banner would stay where nobody sees it.
fn keep(wanted: &Mutex<Option<String>>, unseen: &AtomicBool) {
    let mut shown: Option<Shown> = None;
    let (mut missing, mut looked) = (super::Unseen::default(), Instant::now());
    loop {
        let text = wanted.lock().ok().and_then(|wanted| wanted.clone());
        // A PC that slept in between has not hidden anything all that time.
        let passed = looked.elapsed().min(Duration::from_millis(500));
        looked = Instant::now();
        let seen = shown.as_ref().is_some_and(|shown| shown.up.load(Ordering::SeqCst) && !shown.thread.is_finished());
        unseen.store(missing.too_long(text.is_some(), seen, passed), Ordering::SeqCst);
        let needed = text.is_some() || missing.owes();
        if let Ok(mut drawn) = TEXT.lock() {
            *drawn = text;
        }
        let look = needed.then(Desktop::on_screen).flatten().map(|desktop| (desktop.name(), desktop));
        let same = match (&shown, &look) {
            // A name that Windows does not say is no sign that the desktop is still the same one.
            (Some(shown), Some((name, _))) => name.is_some() && shown.name == *name && !shown.thread.is_finished(),
            (None, None) => true,
            _ => false,
        };
        if same {
            drop(look);
        } else {
            if let Some(Shown { stop, thread, desktop, .. }) = shown.take() {
                stop.store(true, Ordering::SeqCst);
                let _ = thread.join();
                // The only thread that was on it has ended, so Windows lets it be closed.
                drop(desktop);
            }
            if let Some((name, desktop)) = look {
                let (desktop, stop, up) = (Arc::new(desktop), Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
                let (there, told, is_up) = (desktop.clone(), stop.clone(), up.clone());
                shown = Some(Shown { desktop, name, stop, up, thread: std::thread::spawn(move || show_until(&there, &told, &is_up)) });
            }
        }
        std::thread::sleep(Duration::from_millis(if shown.is_some() { 50 } else { 250 }));
    }
}

/// Has the window on `desktop` until `stop`, shown while there is a text, and says in `up` that it is there. It ends a
/// moment later by itself when there can be no window, and `keep` tries again.
fn show_until(desktop: &Desktop, stop: &AtomicBool, up: &AtomicBool) {
    /// Other programs with Windows' mark for accessibility (its on-screen keyboard) stand as high as the banner, and the
    /// one that was lifted last covers the others.
    const LIFT: Duration = Duration::from_secs(1);
    // SAFETY: this thread has no window yet, and the handle stays open until it has ended.
    let there = unsafe { SetThreadDesktop(desktop.0) } != 0;
    let handle = if there { make_window() } else { null_mut() };
    if handle.is_null() {
        std::thread::sleep(Duration::from_millis(250));
        return;
    }
    up.store(true, Ordering::SeqCst);
    let (mut lifted, mut drawn) = (Instant::now(), None);
    while !stop.load(Ordering::SeqCst) {
        // SAFETY: the usual message loop of the thread that owns the window.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let text = TEXT.lock().ok().and_then(|text| text.clone());
        let new = text != drawn;
        if new {
            // SAFETY: the window is this thread's.
            unsafe {
                InvalidateRect(handle, null(), 0);
                ShowWindow(handle, if text.is_some() { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
            drawn = text;
        }
        if new || lifted.elapsed() >= LIFT {
            lifted = Instant::now();
            // SAFETY: the window is this thread's.
            unsafe { SetWindowPos(handle, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    // SAFETY: the window is this thread's.
    unsafe { DestroyWindow(handle) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::StationsAndDesktops::CreateDesktopW;

    /// A desktop nobody sees: it is made and never switched to.
    fn desktop(name: &[u16]) -> Desktop {
        const ALL: u32 = 0x1000_0000;
        let name: Vec<u16> = name.iter().copied().chain([0]).collect();
        // SAFETY: the name ends in zero, and the `Desktop` closes the handle.
        let made = unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, ALL, null()) };
        assert!(!made.is_null(), "{}", std::io::Error::last_os_error());
        Desktop(made)
    }

    #[test]
    fn a_desktop_is_told_apart_whatever_its_name_is() {
        let long = |last: &str| wide(&format!("{:x<199}{last}", format!("remvanta-test-{}-", std::process::id())))[..200].to_vec();
        assert_eq!(desktop(&long("a")).name(), Some(long("a")));
        assert_ne!(desktop(&long("a")).name(), desktop(&long("b")).name());
        // Not text at all: as text, both would be the same sign.
        let odd = |unit: u16| [&wide("remvanta-test-")[..14], &[unit]].concat();
        assert_ne!(desktop(&odd(0xD800)).name(), desktop(&odd(0xD801)).name());
    }
}
