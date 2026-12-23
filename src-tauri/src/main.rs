// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    if let Some(done) = aiwm_core::docmodel::pdf::run_as_reader() {
        return done;
    }
    aiwm_tauri_lib::run();
    std::process::ExitCode::SUCCESS
}
