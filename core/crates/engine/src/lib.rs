//! Remvanta's engine: everything an app needs except its windows.
//!
//! An app starts an [`Engine`], sends it [`Command`]s and receives [`Event`]s. Decoded
//! video frames arrive through a [`FrameSink`]. The engine never shows anything and never
//! decides for the person: a session request becomes an event, and nothing is shared until
//! the app answers it.

#[macro_use]
mod log;

mod api;
pub mod audio;
pub mod capture;
pub mod clipboard;
mod devkey;
mod direct;
mod disk;
mod ending;
pub mod files;
mod grant;
pub mod input;
pub mod keys;
#[cfg(target_os = "linux")]
mod linux;
mod look;
#[cfg(target_os = "macos")]
mod macos;
mod outbox;
pub mod permissions;
mod rtc;
mod runtime;
mod store;
#[cfg(test)]
mod testserver;
pub mod update;
#[cfg(windows)]
mod windows;
mod worker;

pub use api::ApiError;
pub use audio::AudioMode;
pub use clipboard::ClipboardMode;
pub use clipboard::set_gate as set_clipboard_gate;
pub use devkey::{Hardware, KeyStore};
pub use direct::{
    Secret,
    book::{HandOver, Recent},
    nearby::Nearby,
    password::{PasswordFile, make as make_password},
};
pub use input::{InputEvent, InputMode};
pub use look::{LookFailed, ServerFound, look_at_server};
pub use runtime::{Asking, Command, Config, Engine, Event, Frame, FrameSink, Known};
pub use store::copy_identity;
pub use update::UpdateConfig;
pub use worker::{FilesWorker, Front, Inside, Running, Worker, serve as serve_files};

/// Writes one line to the log file for the app around the core (an update it installs, for
/// one). The same rule holds: never a secret or anything a person typed.
pub fn note(text: &str) {
    log::write(format_args!("{text}"));
}

/// Starts the log file in `folder` for a program around the core that runs no engine (the
/// Windows service, which only keeps its helper alive).
pub fn log_to(folder: &std::path::Path) {
    log::init(folder);
}

/// Windows: what Ctrl+Alt+Delete from a controller does. See `windows.rs`.
/// The kind of a session's id, for programs that keep track of sessions.
pub use uuid::Uuid;
#[cfg(windows)]
pub use windows::on_secure_attention;
