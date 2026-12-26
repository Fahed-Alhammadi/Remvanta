// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod files;
mod firewall;
mod frames;
mod hooks;
mod links;
#[cfg(target_os = "macos")]
mod mac;
mod paths;
mod pipe;
mod service;
mod settings;
mod shell;
mod tpm;
mod track;
mod tray;
mod trial;
mod updater;
mod windows;

use tauri::Manager;

fn main() {
    files::run_if_asked();
    // On Windows and Linux the same program is also the system service and its helper: a
    // first word picks that role, and the app itself never starts.
    #[cfg(any(windows, target_os = "linux"))]
    {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        match service::word(&arguments) {
            service::Word::App => {}
            role => std::process::exit(service::system::run(role)),
        }
    }
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mut context = tauri::generate_context!();
    if let [word, folder] = arguments.as_slice()
        && word == trial::WORD
    {
        return tried(context, folder.into());
    }
    // A development build is an app of its own: it never stands in for an installed Remvanta.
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
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(pipe::Pipe::new())
        .manage(frames::Frames::default())
        .manage(updater::Updater::default())
        .invoke_handler(tauri::generate_handler![
            pipe::core_send,
            pipe::core_ready,
            pipe::pick_file,
            shell::app_info,
            shell::app_set,
            shell::service_status,
            shell::service_switch,
            shell::service_direct,
            shell::service_set_up,
            shell::open_link,
            shell::show_log,
            shell::permissions,
            shell::permission_ask,
            shell::app_quit,
            firewall::firewall_state,
            firewall::firewall_open,
            updater::update_check,
            updater::update_install,
            frames::frames_open,
            frames::frames_drawn,
            frames::frames_close,
            hooks::dev_option_of,
            hooks::window_dump
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let state_dir = pipe::state_dir(&handle)?;
            // A Mac starts its login items without arguments: the system says so instead.
            #[cfg(target_os = "macos")]
            let background = background || mac::started_at_login();
            let background = updater::started_again(&state_dir, std::time::SystemTime::now()).map_or(background, |show| !show);
            app.manage(shell::Shell::new(state_dir));
            tray::start(&handle);
            pipe::start(&handle)?;
            updater::start(&handle);
            if !background {
                windows::main(&handle)?;
            }
            // Started with no window, a Mac shows the app in the menu bar only.
            windows::dock(&handle, None);
            // Test hook `REMVANTA_QUIT_FILE=<file>`: the app quits, as from its tray menu,
            // when the file appears.
            if let Some(file) = hooks::dev_option("QUIT_FILE") {
                let app = handle.clone();
                std::thread::spawn(move || {
                    while !std::path::Path::new(&file).exists() {
                        std::thread::sleep(std::time::Duration::from_millis(300));
                    }
                    app.exit(0);
                });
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

/// This version is not installed yet: the one that is started it to see whether it works on
/// this computer (`trial.rs`). Everything starts as it always does, but nobody sees it and it
/// leaves nothing behind outside its folder: no window, no tray, no start-up entry.
fn tried(context: tauri::Context, folder: std::path::PathBuf) {
    trial::stay(|| std::process::exit(0));
    let builder = tauri::Builder::default();
    // Set before it runs: else a Mac shows it in the Dock for a moment.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    #[allow(unused_mut)]
    let mut app = builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            app.manage(pipe::try_out(app.handle(), folder)?);
            Ok(())
        })
        .build(context)
        .expect("the app could not start");
    #[cfg(target_os = "macos")]
    app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
    app.run(|_, event| {
        if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
            api.prevent_exit();
        }
    });
}
