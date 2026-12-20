// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod hooks;
mod paths;
mod pipe;
mod track;
mod windows;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .manage(pipe::Pipe::new())
        .invoke_handler(tauri::generate_handler![pipe::core_send, pipe::core_ready, hooks::dev_option_of, hooks::window_dump])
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
