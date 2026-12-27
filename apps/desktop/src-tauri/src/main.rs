// No console window behind the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod autostart;
mod files;
mod firewall;
mod hooks;
mod links;
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "macos")]
mod mac;
mod panel;
mod paths;
mod pipe;
#[cfg(unix)]
mod relaunch;
mod service;
mod settings;
mod shell;
mod standing;
#[cfg(test)]
#[path = "../../../../core/crates/engine/src/testfolder.rs"]
mod testfolder;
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
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(pipe::Pipe::default())
        .manage(updater::Updater::default())
        .invoke_handler(tauri::generate_handler![
            pipe::core_send,
            pipe::core_ready,
            shell::app_info,
            shell::app_set,
            shell::standing,
            shell::add_here,
            shell::set_up_service,
            shell::service_repair,
            shell::service_leave,
            shell::service_switch,
            shell::open_link,
            shell::show_log,
            shell::permissions,
            shell::permission_ask,
            shell::app_quit,
            panel::panel_height,
            panel::panel_do,
            panel::wanted_page,
            updater::update_check,
            updater::update_install,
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
            app.manage(panel::Panel::default());
            tray::start(&handle);
            panel::prepare(&handle);
            pipe::start(&handle)?;
            standing::start(&handle);
            updater::start(&handle);
            if !background {
                windows::main(&handle)?;
            }
            // Started with no window, a Mac shows the app in the menu bar only.
            windows::dock(&handle, None);
            // Test hook `REMVANTA_PANEL=open`: the panel, as after a click on the icon. With `REMVANTA_PANEL_STAY`
            // it stays although another window has the keyboard.
            if hooks::dev_option("PANEL").as_deref() == Some("open") {
                panel::show(&handle);
            }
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
