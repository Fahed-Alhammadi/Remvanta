// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod frames;
mod hooks;
mod paths;
mod pipe;
mod track;
mod tray;
mod windows;

use tauri::Manager;

fn main() {
    // A development build is an app of its own: it never stands in for an installed Remvanta.
    let mut context = tauri::generate_context!();
    if paths::DEV {
        context.config_mut().identifier = "io.remvanta.desktop.dev".into();
    }
    // Started with the computer, the app shows no window: it is there to be reached.
    let background = std::env::args().any(|argument| argument == "--background");
    tauri::Builder::default()
        // One running copy. Starting the app again shows the window of the copy that runs.
        .plugin(tauri_plugin_single_instance::init(|app, _arguments, _folder| {
            let _ = windows::main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(pipe::Pipe::new())
        .manage(frames::Frames::default())
        .invoke_handler(tauri::generate_handler![
            pipe::core_send,
            pipe::core_ready,
            pipe::pick_file,
            pipe::app_quit,
            frames::frames_open,
            frames::frames_drawn,
            frames::frames_close,
            hooks::dev_option_of,
            hooks::window_dump
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            tray::start(&handle);
            pipe::start(&handle)?;
            if !background {
                windows::main(&handle)?;
            }
            Ok(())
        })
        .build(context)
        .expect("the app could not start")
        .run(|app, event| match event {
            // The last window closing does not stop the app; only Quit does.
            tauri::RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            tauri::RunEvent::Exit => app.state::<pipe::Pipe>().shutdown(),
            _ => {}
        });
}
