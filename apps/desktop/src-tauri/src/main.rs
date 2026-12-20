// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod frames;
mod hooks;
mod paths;
mod pipe;
mod track;
mod windows;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(pipe::Pipe::new())
        .manage(frames::Frames::default())
        .invoke_handler(tauri::generate_handler![
            pipe::core_send,
            pipe::core_ready,
            pipe::pick_file,
            frames::frames_open,
            frames::frames_drawn,
            frames::frames_close,
            hooks::dev_option_of,
            hooks::window_dump
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            pipe::start(&handle)?;
            windows::main(&handle)?;
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("the app could not start")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                app.state::<pipe::Pipe>().shutdown();
            }
        });
}
