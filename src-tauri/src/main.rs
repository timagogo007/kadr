#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod cli;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod startup;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    use tauri::Manager;

    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if !args.is_empty() {
        return cli::run(&args);
    }
    if !kadr_platform::windows::supports_desktop() {
        kadr_platform::windows::show_startup_error(
            include_str!("../locales/startup.en.txt").trim(),
        );
        return ExitCode::FAILURE;
    }
    // Do not interpret forwarded single-instance arguments as commands.
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            desktop::bootstrap,
            desktop::analyze_pc,
            desktop::measure_epic,
            desktop::measure_local,
            desktop::save_settings,
            desktop::get_history,
            desktop::export_report,
            desktop::preview_apply,
            desktop::preview_revert,
            desktop::execute_plan
        ])
        .setup(|app| {
            desktop::open(app)?;
            Ok(())
        })
        .run(tauri::generate_context!());
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::FAILURE
}
