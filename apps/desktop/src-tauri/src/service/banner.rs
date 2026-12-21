//! The banner of the system service's helper: a strip at the top of the screen while
//! someone is connected. It is drawn on whichever screen Windows shows (the desktop, the
//! lock screen, the sign-in screen), so a person who walks up to the PC always sees it, and
//! a click on it ends the connection. Plain Windows drawing: no web page runs as the system.

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows_sys::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteObject, DrawTextW,
    EndPaint, FillRect, PAINTSTRUCT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop, UOI_NAME,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetSystemMetrics, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassW, SM_CXSCREEN, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage, WM_LBUTTONUP, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// What the window draws, and whether it was clicked. One banner per process.
static TEXT: Mutex<String> = Mutex::new(String::new());
static CLICKED: AtomicBool = AtomicBool::new(false);

/// The helper's handle on its banner.
#[derive(Clone, Default)]
pub struct Banner {
    wanted: Arc<Mutex<Option<String>>>,
}

impl Banner {
    /// Starts the thread that keeps the banner on the screen that is shown.
    pub fn start() -> Banner {
        let banner = Banner::default();
        let wanted = banner.wanted.clone();
        std::thread::spawn(move || keep(&wanted));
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
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The name of the desktop that is on screen ("Default", "Winlogon"), with its handle.
/// The name of the desktop Windows shows now: "Default" for a signed-in person's own,
/// "Winlogon" for the lock, sign-in and Ctrl+Alt+Del screens. Empty when it cannot be read.
pub fn desktop_on_screen() -> String {
    match input_desktop() {
        Some((desktop, name)) => {
            // SAFETY: the handle was opened by `input_desktop` for this call alone.
            unsafe { CloseDesktop(desktop) };
            name
        }
        None => String::new(),
    }
}

fn input_desktop() -> Option<(HDESK, String)> {
    /// Every right on the desktop (GENERIC_ALL).
    const ALL: u32 = 0x1000_0000;
    // SAFETY: the buffer is as long as the call is told, and the handle goes to the caller.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, ALL);
        if desktop.is_null() {
            return None;
        }
        let mut name = [0u16; 128];
        let mut needed = 0u32;
        GetUserObjectInformationW(desktop, UOI_NAME, name.as_mut_ptr().cast(), (name.len() * 2) as u32, &mut needed);
        let length = name.iter().position(|unit| *unit == 0).unwrap_or(0);
        Some((desktop, String::from_utf16_lossy(&name[..length])))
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
                let mut text: Vec<u16> = TEXT.lock().map(|text| text.encode_utf16().collect()).unwrap_or_default();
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
        let handle = CreateWindowExW(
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
        );
        if !handle.is_null() {
            ShowWindow(handle, SW_SHOWNOACTIVATE);
        }
        handle
    }
}

/// The banner's thread: one window, on the desktop that is on screen, with the wanted text.
fn keep(wanted: &Mutex<Option<String>>) {
    let mut shown: Option<(HWND, String, String)> = None; // window, text, desktop name
    let mut held: HDESK = null_mut();
    loop {
        let text = wanted.lock().ok().and_then(|wanted| wanted.clone());
        let desktop = input_desktop();
        let name = desktop.as_ref().map(|(_, name)| name.clone()).unwrap_or_default();
        let same = match (&shown, &text) {
            (Some((_, shown_text, shown_desktop)), Some(text)) => shown_text == text && *shown_desktop == name,
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some((handle, _, _)) = shown.take() {
                // SAFETY: the window is this thread's.
                unsafe { DestroyWindow(handle) };
            }
            if let (Some(text), Some((desktop, _))) = (&text, &desktop) {
                if let Ok(mut drawn) = TEXT.lock() {
                    drawn.clone_from(text);
                }
                // A thread may change desktops only while it has no window, which is now.
                // SAFETY: the handle stays open in `held` while the thread is on it.
                if unsafe { SetThreadDesktop(*desktop) } != 0 {
                    if !held.is_null() {
                        // SAFETY: the thread has left that desktop.
                        unsafe { CloseDesktop(held) };
                    }
                    held = *desktop;
                    let handle = make_window();
                    if !handle.is_null() {
                        shown = Some((handle, text.clone(), name.clone()));
                    }
                }
            }
        }
        if let Some((desktop, _)) = desktop
            && desktop != held
        {
            // SAFETY: a handle that was only looked at.
            unsafe { CloseDesktop(desktop) };
        }
        // SAFETY: the usual message loop of the thread that owns the window.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(if shown.is_some() { 50 } else { 250 }));
    }
}
