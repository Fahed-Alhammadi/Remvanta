//! What the Linux helper draws itself, with nothing but the X server: the strip at the top
//! of the screen while someone is connected, and the question with Yes and No. Both must
//! show at the sign-in screen too, where no desktop and no toolkit can be counted on.
//!
//! The letters come from the one font every X server carries, which knows Western European
//! letters only; anything else in a name shows as a question mark.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeGCAux, ConfigureWindowAux, ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, Gcontext, GrabMode, GrabStatus,
    InputFocus, PropMode, Rectangle, StackMode, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::seat;

/// Remvanta's dark blue, a lighter blue for the button that says yes, and white.
const BACK: (u8, u8, u8) = (0x14, 0x2A, 0x50);
const YES: (u8, u8, u8) = (0x2F, 0x6F, 0xD0);
const NO: (u8, u8, u8) = (0x4A, 0x55, 0x68);
const FRONT: (u8, u8, u8) = (0xFF, 0xFF, 0xFF);

/// The names windows carry, so a person's tools (and the tests) can find them.
pub const STRIP_NAME: &str = "Remvanta sharing banner";
pub const QUESTION_NAME: &str = "Remvanta question";

type Failed = Box<dyn std::error::Error>;

/// A connection to the screen with what drawing needs.
struct Canvas {
    connection: RustConnection,
    /// Which of the server's screens this is.
    number: usize,
    root: Window,
    gc: Gcontext,
    /// A letter's width, and how far it reaches above and below its line.
    letter: (i16, i16, i16),
    /// The monitor things are put on: left, top, width, height.
    area: (i16, i16, u16, u16),
    /// Who had the keyboard before a window of ours appeared.
    typing: std::cell::Cell<Window>,
    /// The name under which a desktop's compositor announces itself, and who held it last.
    composer: (u32, std::cell::Cell<Window>),
}

/// "Wherever the pointer is": what the keyboard follows when no window has it.
const POINTER_ROOT: Window = 1;

impl Canvas {
    fn open() -> Result<Canvas, Failed> {
        let (connection, number) = x11rb::connect(None)?;
        let screen = &connection.setup().roots[number];
        let root = screen.root;
        let mut area = (0, 0, screen.width_in_pixels, screen.height_in_pixels);
        // With several monitors: the main one, not the middle of all of them.
        if let Ok(reply) = connection.randr_get_monitors(root, true).map_err(Failed::from).and_then(|cookie| Ok(cookie.reply()?)) {
            let main = reply.monitors.iter().find(|monitor| monitor.primary).or(reply.monitors.first());
            if let Some(monitor) = main.filter(|monitor| monitor.width > 0 && monitor.height > 0) {
                area = (monitor.x, monitor.y, monitor.width, monitor.height);
            }
        }
        let font = connection.generate_id()?;
        // A larger one where the computer has it; "fixed" is built into every X server.
        let mut opened = false;
        for name in ["10x20", "9x15bold", "fixed"] {
            if connection.open_font(font, name.as_bytes())?.check().is_ok() {
                opened = true;
                break;
            }
        }
        if !opened {
            return Err("no font".into());
        }
        let about = connection.query_font(font)?.reply()?;
        let letter = (about.max_bounds.character_width.max(1), about.font_ascent, about.font_descent);
        let gc = connection.generate_id()?;
        connection.create_gc(gc, root, &CreateGCAux::new().font(font))?.check()?;
        let composer = connection.intern_atom(false, format!("_NET_WM_CM_S{number}").as_bytes())?.reply()?.atom;
        let holder = connection.get_selection_owner(composer)?.reply()?.owner;
        Ok(Canvas {
            connection,
            number,
            root,
            gc,
            letter,
            area,
            typing: std::cell::Cell::new(POINTER_ROOT),
            composer: (composer, std::cell::Cell::new(holder)),
        })
    }

    fn color(&self, (red, green, blue): (u8, u8, u8)) -> Result<u32, Failed> {
        let screen = &self.connection.setup().roots[self.number];
        let wide = |part: u8| u16::from(part) * 257;
        Ok(self.connection.alloc_color(screen.default_colormap, wide(red), wide(green), wide(blue))?.reply()?.pixel)
    }

    fn line_height(&self) -> i16 {
        self.letter.1 + self.letter.2
    }

    /// A window nothing decorates or moves, on top of everything, centred across the monitor.
    fn window(&self, name: &str, top: i16, width: u16, height: u16) -> Result<Window, Failed> {
        let window = self.connection.generate_id()?;
        let (left, _, across, _) = self.area;
        let x = left + ((i32::from(across) - i32::from(width)) / 2).max(0) as i16;
        let settings = CreateWindowAux::new()
            .background_pixel(self.color(BACK)?)
            .override_redirect(1)
            .event_mask(EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::FOCUS_CHANGE);
        // Whoever is typing goes on typing: at a sign-in screen that is the password.
        let had = self.connection.get_input_focus()?.reply()?.focus;
        self.typing.set(if had == x11rb::NONE { POINTER_ROOT } else { had });
        self.connection
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                window,
                self.root,
                x,
                top,
                width,
                height,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &settings,
            )?
            .check()?;
        self.connection.change_property8(PropMode::REPLACE, window, AtomEnum::WM_NAME, AtomEnum::STRING, name.as_bytes())?;
        // A notice that takes no keys. Sign-in screens have no window manager and some
        // (LightDM's) hand the keyboard to every new window that does not say this.
        let kind = self.connection.intern_atom(false, b"_NET_WM_WINDOW_TYPE")?.reply()?.atom;
        let notice = self.connection.intern_atom(false, b"_NET_WM_WINDOW_TYPE_NOTIFICATION")?.reply()?.atom;
        self.connection.change_property32(PropMode::REPLACE, window, kind, AtomEnum::ATOM, &[notice])?;
        // WM_HINTS: the input field is given (flag 1) and says no.
        self.connection.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_HINTS,
            AtomEnum::WM_HINTS,
            &[1, 0, 0, 0, 0, 0, 0, 0, 0],
        )?;
        self.connection.map_window(window)?;
        self.raise(window)?;
        Ok(window)
    }

    /// Something gave one of our windows the keyboard all the same: it goes back to who
    /// had it, or to wherever the pointer is when that window is gone.
    fn give_typing_back(&self) -> Result<(), Failed> {
        let back = |to: Window| -> Result<(), Failed> {
            Ok(self.connection.set_input_focus(InputFocus::POINTER_ROOT, to, x11rb::CURRENT_TIME)?.check()?)
        };
        if back(self.typing.get()).is_err() {
            self.typing.set(POINTER_ROOT);
            back(POINTER_ROOT)?;
        }
        Ok(())
    }

    /// True once each time a desktop's compositor starts or stops. One that starts (a person
    /// signed in at the sign-in screen) does not draw windows that were there before it.
    fn composer_changed(&self) -> Result<bool, Failed> {
        let holder = self.connection.get_selection_owner(self.composer.0)?.reply()?.owner;
        Ok(self.composer.1.replace(holder) != holder)
    }

    fn raise(&self, window: Window) -> Result<(), Failed> {
        self.connection.configure_window(window, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        self.connection.flush()?;
        Ok(())
    }

    fn fill(&self, window: Window, color: (u8, u8, u8), x: i16, y: i16, width: u16, height: u16) -> Result<(), Failed> {
        self.connection.change_gc(self.gc, &ChangeGCAux::new().foreground(self.color(color)?))?;
        self.connection.poly_fill_rectangle(window, self.gc, &[Rectangle { x, y, width, height }])?;
        Ok(())
    }

    /// One line of text with its top left corner at x, y.
    fn text(&self, window: Window, on: (u8, u8, u8), x: i16, y: i16, text: &str) -> Result<(), Failed> {
        let letters = seat::plain_letters(text);
        self.connection.change_gc(self.gc, &ChangeGCAux::new().foreground(self.color(FRONT)?).background(self.color(on)?))?;
        // One request carries 255 letters at most.
        self.connection.image_text8(window, self.gc, x, y + self.letter.1, &letters[..letters.len().min(255)])?;
        Ok(())
    }

    fn width_of(&self, text: &str) -> u16 {
        (seat::plain_letters(text).len().min(255) as i32 * i32::from(self.letter.0)).clamp(1, 30_000) as u16
    }
}

/// The strip that says who is connected. A click on it ends the connections.
pub struct Strip {
    tell: mpsc::Sender<Option<String>>,
    clicked: Arc<AtomicBool>,
}

impl Strip {
    pub fn start() -> Strip {
        let (tell, told) = mpsc::channel::<Option<String>>();
        let clicked = Arc::new(AtomicBool::new(false));
        let seen = clicked.clone();
        std::thread::spawn(move || {
            let mut wanted: Option<String> = None;
            let mut canvas: Option<Canvas> = None;
            let mut shown: Option<(Window, String)> = None;
            loop {
                match told.recv_timeout(Duration::from_millis(200)) {
                    Ok(text) => wanted = text,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
                // Anything that goes wrong with the screen: start over at the next round.
                if step(&wanted, &mut canvas, &mut shown, &seen).is_err() {
                    canvas = None;
                    shown = None;
                }
            }
        });
        Strip { tell, clicked }
    }

    pub fn show(&self, text: Option<String>) {
        let _ = self.tell.send(text);
    }

    /// True once after a click.
    pub fn clicked(&self) -> bool {
        self.clicked.swap(false, Ordering::SeqCst)
    }
}

fn step(
    wanted: &Option<String>,
    canvas: &mut Option<Canvas>,
    shown: &mut Option<(Window, String)>,
    clicked: &AtomicBool,
) -> Result<(), Failed> {
    let Some(text) = wanted else {
        if let (Some(canvas), Some((window, _))) = (canvas.as_ref(), shown.take()) {
            canvas.connection.destroy_window(window)?;
            canvas.connection.flush()?;
        }
        return Ok(());
    };
    if canvas.is_none() {
        *canvas = Some(Canvas::open()?);
    }
    let canvas = canvas.as_ref().expect("just opened");
    let pad = 14i16;
    let draw = |window: Window| canvas.text(window, BACK, pad, pad / 2, text).and_then(|()| Ok(canvas.connection.flush()?));
    if canvas.composer_changed()?
        && let Some((old, _)) = shown.take()
    {
        canvas.connection.destroy_window(old)?;
    }
    if shown.as_ref().is_none_or(|(_, drawn)| drawn != text) {
        if let Some((old, _)) = shown.take() {
            canvas.connection.destroy_window(old)?;
        }
        let width = canvas.width_of(text) + 2 * pad as u16;
        let window = canvas.window(STRIP_NAME, canvas.area.1, width, (canvas.line_height() + pad) as u16)?;
        draw(window)?;
        *shown = Some((window, text.clone()));
    }
    let window = shown.as_ref().expect("just shown").0;
    while let Some(event) = canvas.connection.poll_for_event()? {
        match event {
            Event::ButtonPress(press) if press.event == window => clicked.store(true, Ordering::SeqCst),
            Event::FocusIn(focus) if focus.event == window => canvas.give_typing_back()?,
            Event::Expose(_) => draw(window)?,
            _ => {}
        }
    }
    // Whatever opened since: the strip stays on top.
    canvas.raise(window)
}

/// Whether a program holds the keyboard for itself, as a lock screen does (and a menu, for
/// as long as it is open). Asked by trying to take it for a moment. No screen to ask counts
/// as taken.
pub fn keyboard_taken() -> bool {
    let free = || -> Result<bool, Failed> {
        let (connection, number) = x11rb::connect(None)?;
        let root = connection.setup().roots[number].root;
        let got = connection.grab_keyboard(false, root, x11rb::CURRENT_TIME, GrabMode::ASYNC, GrabMode::ASYNC)?.reply()?.status;
        if got != GrabStatus::SUCCESS {
            return Ok(false);
        }
        connection.ungrab_keyboard(x11rb::CURRENT_TIME)?.check()?;
        Ok(true)
    };
    !free().unwrap_or(false)
}

/// Puts a question with Yes and No on the screen and waits for a click. No answer in time,
/// or no screen to ask on, is a no.
pub fn ask(text: &str, wait: Duration) -> bool {
    question(text, wait).unwrap_or(false)
}

fn question(text: &str, wait: Duration) -> Result<bool, Failed> {
    let canvas = Canvas::open()?;
    let pad = 24i16;
    let lines = seat::lines(text, 62);
    let line = canvas.line_height() + 4;
    let width = 62 * canvas.letter.0 as u16 + 2 * pad as u16;
    let button = (canvas.line_height() + 16) as u16;
    let height = (pad + line * (lines.len() as i16 + 1) + pad) as u16 + button + pad as u16;
    let top = canvas.area.1 + ((i32::from(canvas.area.3) - i32::from(height)) / 3).max(0) as i16;
    let window = canvas.window(QUESTION_NAME, top, width, height)?;
    // The two buttons share the bottom: Yes on the left half, No on the right.
    let half = (width - 3 * pad as u16) / 2;
    let buttons_top = height as i16 - pad - button as i16;
    let (yes_left, no_left) = (pad, pad + half as i16 + pad);
    let draw = || -> Result<(), Failed> {
        canvas.text(window, BACK, pad, pad, "Remvanta")?;
        for (number, words) in lines.iter().enumerate() {
            canvas.text(window, BACK, pad, pad + line * (number as i16 + 1), words)?;
        }
        for (left, color, label) in [(yes_left, YES, "Yes"), (no_left, NO, "No")] {
            canvas.fill(window, color, left, buttons_top, half, button)?;
            canvas.text(window, color, left + (half as i16 - canvas.width_of(label) as i16) / 2, buttons_top + 8, label)?;
        }
        Ok(canvas.connection.flush()?)
    };
    draw()?;
    let (started, mut raised) = (Instant::now(), Instant::now());
    let answer = loop {
        if started.elapsed() >= wait {
            break false;
        }
        match canvas.connection.poll_for_event()? {
            Some(Event::ButtonPress(press)) if press.event == window => {
                let (x, y) = (press.event_x, press.event_y);
                let inside = |left: i16| x >= left && x < left + half as i16 && y >= buttons_top && y < buttons_top + button as i16;
                if inside(yes_left) {
                    break true;
                }
                if inside(no_left) {
                    break false;
                }
            }
            Some(Event::FocusIn(focus)) if focus.event == window => canvas.give_typing_back()?,
            Some(Event::Expose(_)) => draw()?,
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(40)),
        }
        if raised.elapsed() > Duration::from_millis(500) {
            raised = Instant::now();
            canvas.raise(window)?;
        }
    };
    canvas.connection.destroy_window(window)?;
    canvas.connection.flush()?;
    Ok(answer)
}
