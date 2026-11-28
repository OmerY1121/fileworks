#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[tauri::command]
fn app_version() -> &'static str {
    fileworks::CORE_VERSION
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            archive_studio::archive_studio_run,
            archive_studio::archive_studio_progress,
            archive_studio::archive_studio_cancel,
            app_version,
            explorer::home_directory,
            explorer::list_directory,
            file_ops::capture_source_identity,
            file_ops::execute_file_operation,
            progress::get_operation_progress,
            progress::cancel_file_operation,
            history::list_operation_history,
            history::run_history_action,
            recycle::recycle_supported,
            recycle::recycle_file,
            startup::startup_location,
            tools::calculate_file_hash,
            tools::compare_file_contents,
            tools::scan_duplicates,
        ])
        .run(tauri::generate_context!())
        .expect("FileWorks desktop failed to start");
}

mod archive_studio;
mod explorer;

mod file_ops;

mod tools;

mod progress;

mod history;

mod recycle;

mod startup;

mod process_lock;
