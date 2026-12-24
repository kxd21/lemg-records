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
use rand::RngCore;
use show_drop::desk::{Desk, Setup};
use tauri::Manager;
use tauri_plugin_opener::OpenerExt;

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

/// Dropbox and the Keychain. A debug build can be pointed at the stand-in
/// Dropbox from the tests instead; release builds have no such switch.
fn dropbox_backend() -> (show_drop::dropbox::Endpoints, Box<dyn show_drop::desk::Vault>) {
    #[cfg(debug_assertions)]
    if let Ok(url) = std::env::var("LEMG_STAND_IN_DROPBOX") {
        struct Memory(std::sync::Mutex<Option<String>>);
        impl show_drop::desk::Vault for Memory {
            fn get(&self) -> Option<String> {
                self.0.lock().unwrap().clone()
            }
            fn set(&self, token: &str) -> anyhow::Result<()> {
                *self.0.lock().unwrap() = Some(token.into());
                Ok(())
            }
            fn clear(&self) {
                *self.0.lock().unwrap() = None;
            }
        }
        let ep = show_drop::dropbox::Endpoints { api: format!("{url}/2"), content: format!("{url}/2"), token: format!("{url}/token") };
        return (ep, Box::new(Memory(Default::default())));
    }
    (Default::default(), Box::new(delivery::dropbox::Keychain))
}

fn open_desk(app: &tauri::AppHandle, config: &AppConfig, paths: &paths::AppPaths) -> anyhow::Result<std::sync::Arc<Desk>> {
    let handle = app.clone();
    let (endpoints, vault) = dropbox_backend();
    let desk = Desk::open(
        Setup {
            dir: paths.app_data.clone(),
            endpoints,
            settings: show_drop::desk::default_settings(&paths.app_data),
            vault,
            open_url: Box::new(move |url| Ok(handle.opener().open_url(url, None::<&str>)?)),
            random: || {
                let mut b = [0u8; 48];
                rand::thread_rng().fill_bytes(&mut b);
                b
            },
        },
        &config.dropbox_key(),
    )?;
    desk.set_ffmpeg(std::path::Path::new(&config.ffmpeg_path).parent().map(|p| p.to_path_buf()).into_iter().collect());
    let later = desk.clone();
    std::thread::spawn(move || later.resume_unfinished());
    Ok(desk)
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
            app.manage(open_desk(app.handle(), &config, &state.paths)?);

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
            commands::test_nas,
            commands::list_mounted_shares,
            commands::list_smb_servers,
            commands::open_connect_to_server,
            commands::mount_network_url,
            commands::pick_directory,
            commands::clear_recents,
            commands::active_ingests,
            commands::desk,
        ])
        .run(tauri::generate_context!())
        .expect("error while running LEMG Records");
}
