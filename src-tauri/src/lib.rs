mod commands;
pub mod config;
mod db;
pub mod delivery;
mod error;
mod guard;
mod models;
mod paths;
pub mod pipeline;
mod recorders;
mod services;
mod state;

use crate::config::AppConfig;
use crate::pipeline::job_queue;
use crate::state::AppState;
use tauri::Manager;

pub fn human_bytes(n: u64) -> String {
    format_bytes(n)
}

fn format_bytes(n: u64) -> String {
    const K: f64 = 1024.0;
    let x = n as f64;
    if x >= K.powi(4) {
        format!("{:.2} TB", x / K.powi(4))
    } else if x >= K.powi(3) {
        format!("{:.2} GB", x / K.powi(3))
    } else if x >= K.powi(2) {
        format!("{:.2} MB", x / K.powi(2))
    } else if x >= K {
        format!("{:.0} KB", x / K)
    } else {
        format!("{n} B")
    }
}

pub fn human_bytes_pub(n: u64) -> String {
    format_bytes(n)
}

#[cfg(test)]
mod formatting_tests {
    use super::format_bytes;

    #[test]
    fn formats_byte_units_at_their_real_thresholds() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(1024_u64.pow(2)), "1.00 MB");
        assert_eq!(format_bytes(1024_u64.pow(3)), "1.00 GB");
        assert_eq!(format_bytes(1024_u64.pow(4)), "1.00 TB");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = human_bytes(0);
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let app_data = app.path().app_data_dir().expect("app data dir");
            let resource_dir = app.path().resource_dir().unwrap_or_else(|_| app_data.clone());
            let paths = crate::paths::AppPaths::new(app_data, resource_dir)?;
            let mut config = AppConfig::load(&paths.config_path);
            if config.dropbox_app_key.is_empty() {
                if let Ok(v) = std::env::var("DROPBOX_APP_KEY") {
                    config.dropbox_app_key = v;
                }
            }
            let _ = config.save(&paths.config_path);
            let db = crate::db::open(&paths.db_path)?;
            crate::db::recover_interrupted(&db)?;
            let (state, wake_rx) = AppState::new(db, config.clone(), paths);
            app.manage(state.clone());

            // Auto-mount NAS on startup (uses cached Keychain creds, non-blocking for /Volumes paths).
            if !config.nas_root.trim().is_empty() {
                let cfg = config.clone();
                std::thread::spawn(move || {
                    crate::services::drive_monitor::auto_mount_nas(&cfg);
                });
            }

            let handle = app.handle().clone();
            std::thread::spawn(move || {
                job_queue::worker_loop(handle, wake_rx, state);
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::get_home_state,
            commands::inspect_volume,
            commands::submit_show,
            commands::list_shows,
            commands::get_show_health,
            commands::get_ingest,
            commands::list_classifications,
            commands::update_classification,
            commands::confirm_review,
            commands::pause_ingest,
            commands::resume_ingest,
            commands::cancel_recording,
            commands::retry_task,
            commands::preview_frames,
            commands::preview_volume_file,
            commands::dropbox_status,
            commands::dropbox_connect,
            commands::dropbox_disconnect,
            commands::test_nas,
            commands::test_dropbox,
            commands::list_mounted_shares,
            commands::list_smb_servers,
            commands::open_connect_to_server,
            commands::mount_network_url,
            commands::pick_directory,
            commands::clear_recents,
            commands::active_ingests,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LEMG Records");
}
