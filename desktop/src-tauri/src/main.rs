#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

static TURKISH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn turkish() -> bool {
    TURKISH.load(std::sync::atomic::Ordering::Relaxed)
}

fn localize(en: &'static str, tr: &'static str) -> &'static str {
    if turkish() { tr } else { en }
}

#[tauri::command]
fn app_version(locale: Option<String>) -> &'static str {
    if let Some(language) = locale {
        TURKISH.store(language == "tr", std::sync::atomic::Ordering::Relaxed);
    }
    fileonaut::CORE_VERSION
}

fn main() {
    if fileonaut::integrity::check().is_err() {
        eprintln!("Fileonaut integrity check failed. Reinstall from a verified release.");
        std::process::exit(1);
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            terms::terms_record,
            delivery_guard::delivery_prepare,
            delivery_guard::delivery_publish,
            delivery_guard::delivery_cancel,
            delivery_guard::delivery_verify,
            delivery_guard::delivery_startup,
            delivery_guard::delivery_recover,
            delivery_guard::delivery_pending_recovery,
            signed_update::signed_update_available,
            signed_update::signed_update_check,
            signed_update::signed_update_download,
            signed_update::signed_update_review,
            signed_update::signed_update_install,
            fileflow::fileflow_save_definition,
            fileflow::fileflow_load_definition,
            fileflow::fileflow_validate_definition,
            fileflow::fileflow_pick,
            fileflow::fileflow_preview,
            fileflow::fileflow_cancel_preview,
            fileflow::fileflow_queue_copy,
            fileflow::fileflow_discard_queued,
            fileflow::fileflow_confirm_action,
            fileflow::fileflow_confirm_copy,
            fileflow::fileflow_monitor,
            archive_studio::archive_studio_run,
            archive_studio::archive_studio_progress,
            archive_studio::archive_studio_cancel,
            app_version,
            compare_studio::compare_studio_run,
            compare_studio::compare_studio_cancel,
            compare_studio::compare_studio_last_id,
            compare_studio::session::compare_studio_capture_baseline,
            compare_studio::session::compare_studio_merge_preview,
            compare_studio::session::compare_studio_merge_prepare,
            compare_studio::session::compare_studio_merge_execute_volumes,
            compare_studio::session::compare_studio_merge_execute,
            compare_studio::session::compare_studio_merge_rollback,
            compare_studio::session::compare_studio_merge_close,
            compare_studio::session::compare_studio_save_baseline,
            compare_studio::session::compare_studio_load_baseline,
            compare_studio::session::compare_studio_inspect_checkpoint,
            compare_studio::session::compare_studio_recover_volume,
            compare_studio::session::compare_studio_restore_original,
            compare_studio::session::compare_studio_restore_preserving_replacement,
            explorer::home_directory,
            explorer::list_directory,
            folder_watch::folder_changed,
            file_ops::capture_source_identity,
            file_ops::execute_file_operation,
            progress::get_operation_progress,
            workspace_tools::fw_copy_limit,
            workspace_tools::fw_last_copy,
            progress::cancel_file_operation,
            history::list_operation_history,
            history::run_history_action,
            recycle::recycle_supported,
            recycle::recycle_file,
            recycle::recycle_folder,
            startup::startup_location,
            archive_helper::archive_helper,
            workspace_actions::workspace_action,
            file_users::fw_file_users,
            workspace_actions::preview_bytes,
            native_archive::native_archive,
            native_archive::archive_estimate,
            native_archive::tools::archive_tool,
            native_archive::tools::preview_member,
            tools::calculate_file_hash,
            tools::compare_file_contents,
            tools::scan_duplicates,
            storage::storage_scan_directory,
            storage::storage_cancel_scan,
            storage::storage_directory_page,
            storage::storage_file_page,
            storage::storage_clear_scan,
            storage::storage_scope_summary,
            storage::storage_scope_page,
            storage::storage_treemap,
            storage::storage_volume_page,
            storage::storage_probe_volume,
            storage::health::storage_capacity_health,
            storage::health::storage_duplicate_health,
            storage::health::advice::storage_health_recommendations,
            storage::health::advice::storage_health_export,
            storage::duplicates::storage_scan_duplicates,
            storage::duplicates::cleanup::storage_cleanup_preview,
            storage::duplicates::cleanup::storage_cancel_cleanup_simulation,
            storage::duplicates::cleanup::review::storage_prepare_cleanup_plan,
            storage::duplicates::cleanup::review::storage_get_cleanup_plan,
            storage::duplicates::cleanup::review::storage_discard_cleanup_plan,
            storage::duplicates::cleanup::review::execution::storage_execute_cleanup_plan,
            storage::duplicates::cleanup::review::execution::storage_cancel_cleanup_execution,
            storage::duplicates::cleanup::review::execution::recovery::storage_cleanup_recovery_page,
            storage::duplicates::cleanup::review::execution::recovery::storage_restore_cleanup_move,
            storage::duplicates::storage_cancel_duplicates,
            storage::duplicates::storage_duplicate_group_page,
            storage::duplicates::storage_duplicate_copy_page,
            storage::duplicates::storage_duplicate_path_page,
            storage::duplicates::storage_clear_duplicates,
            storage::photos::storage_scan_similar_photos,
            storage::photos::storage_cancel_photo_scan,
            storage::photos::storage_photo_page,
            storage::photos::storage_photo_match_page,
            storage::photos::storage_clear_photo_scan,
            storage::photos::comparison::storage_open_photo_comparison,
            storage::photos::comparison::storage_photo_preview,
            storage::photos::comparison::storage_select_photo,
            storage::photos::comparison::storage_close_photo_comparison,
            storage::passport::storage_passport_track,
            storage::passport::storage_passport_get,
            storage::passport::storage_passport_page,
            storage::passport::storage_passport_refresh,
            storage::passport::storage_passport_associate,
            storage::passport::storage_passport_history,
            storage::passport::storage_passport_export,
            storage::passport::storage_passport_delete,
            storage::passport::storage_passport_clear_all,
            storage::passport::storage_file_family,
            storage::passport::storage_guardian_assess,
        ])
        .run(tauri::generate_context!())
        .expect("Fileonaut desktop failed to start");
}

mod archive_studio;
mod delivery_guard;
mod explorer;
mod folder_watch;
mod terms;

mod file_ops;

mod tools;

mod progress;

mod fileflow;
mod history;

mod recycle;

mod archive_helper;
mod file_users;
mod native_archive;
mod signed_update;
mod startup;
mod workspace_actions;
mod workspace_tools;

mod process_lock;

mod storage;

mod compare_studio;
mod protected_data;
