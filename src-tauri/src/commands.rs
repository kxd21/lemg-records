use crate::config::AppConfig;
use crate::db;
use crate::delivery::dropbox as dropbox_delivery;
use crate::guard::SourceGuard;
use crate::models::*;
use crate::pipeline::job_queue::{analyze_ingest, space_check};
use crate::pipeline::transcode_engine;
use crate::services::{drive_monitor, ffmpeg, media_scanner, metadata_extractor, naming_engine};
use crate::state::AppState;
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

fn state(app: &AppHandle) -> Arc<AppState> {
    Arc::clone(&app.state::<Arc<AppState>>())
}

fn require_media_engine(state: &AppState) -> Result<(), String> {
    let config = state.config.read().clone();
    let report = ffmpeg::probe_media_engine(&config, &state.paths);
    if report.healthy {
        Ok(())
    } else {
        Err(format!(
            "REFUSE:Media engine is not healthy. {}",
            report.message
        ))
    }
}

fn load_ingest_detail(state: &AppState, ingest_id: i64) -> Result<IngestDetail> {
    let db = state.db.lock();
    let ingest = db::ingest_item(&db, ingest_id)?;
    let show_id = db::ingest_show_id(&db, ingest_id)?;
    let show = match show_id {
        Some(id) => Some(db::load_show(&db, id)?),
        None => None,
    };
    let (status, mount, staging, dup_of, space_warning, space_ack) = db::ingest_row(&db, ingest_id)?;
    let _ = status;
    let recordings = db::load_recordings(&db, ingest_id)?;
    let duplicate = dup_of
        .and_then(|id| db::find_duplicate_for_ingest(&db, id).ok())
        .flatten();
    let config = state.config.read().clone();
    let space = if let Some(st) = &staging {
        space_check(&db, ingest_id, &config, Path::new(st)).ok().map(|mut s| {
            if space_warning != 0 && space_ack == 0 {
                s.warning = true;
            }
            s
        })
    } else {
        None
    };
    Ok(IngestDetail {
        paused: ingest.status == "Paused" || state.control.is_paused(),
        ingest,
        show,
        source_mount_path: mount,
        source_name: db::volume_name(&db, ingest_id).ok().flatten(),
        staging_path: staging,
        space,
        duplicate,
        recordings,
    })
}

#[tauri::command]
pub fn get_config(app: AppHandle) -> AppConfig {
    state(&app).config.read().clone()
}

#[tauri::command]
pub fn save_config(app: AppHandle, config: AppConfig) -> Result<(), String> {
    let state = state(&app);
    dropbox_delivery::store_app_secret(&config.dropbox_app_secret);
    config.save(&state.paths.config_path).map_err(|e| e.to_string())?;
    *state.config.write() = config;
    state.wake();
    Ok(())
}

#[tauri::command]
pub fn get_home_state(app: AppHandle) -> Result<HomeState, String> {
    let state = state(&app);
    let config = state.config.read().clone();
    let engine = ffmpeg::probe_media_engine(&config, &state.paths);
    let mut volumes = drive_monitor::list_volumes(&config).map_err(|e| e.to_string())?;
    for vol in &mut volumes {
        let db = state.db.lock();
        if let Ok(vid) = db::upsert_volume(
            &db,
            &vol.volume_uuid,
            &vol.serial,
            &vol.name,
            vol.capacity_bytes as i64,
            &vol.protocol,
            &vol.media_name,
        ) {
            vol.duplicate = db::find_duplicate_for_volume(&db, vid).ok().flatten();
        }
    }
    let db = state.db.lock();
    let all = db::list_ingest_items(&db, "", 40).unwrap_or_default();
    let active: Vec<_> = all
        .iter()
        .filter(|i| {
            matches!(
                i.status.as_str(),
                "Needs Review"
                    | "ShowInfoEntered"
                    | "Analyzing"
                    | "Queued"
                    | "Transcoding"
                    | "Verifying"
                    | "Delivering"
                    | "Waiting for NAS"
                    | "Waiting for Dropbox"
                    | "Waiting for source"
                    | "Paused"
            )
        })
        .cloned()
        .collect();
    let problems: Vec<_> = all
        .iter()
        .filter(|i| i.status == "Failed" || i.failed_count > 0)
        .cloned()
        .collect();
    // Recent is successful, completed work. Failed ingests remain actionable in
    // Problems and are never removed by the lightweight "clear recent" action.
    let recent = db::list_ingest_items(
        &db,
        "WHERE i.status = 'Delivered' AND i.hidden_from_recent = 0",
        12,
    )
    .unwrap_or_default();
    let shows = db::structure::list_shows(&db).unwrap_or_default();
    // "Connected" should mean "we can silently refresh/authorize using the saved refresh token".
    let dropbox_probe = dropbox_delivery::probe(&config.dropbox_app_key);
    Ok(HomeState {
        volumes,
        recent_ingests: recent,
        active_ingests: active,
        problems,
        shows,
        ffmpeg_ok: engine.healthy,
        ffmpeg_error: if engine.healthy {
            None
        } else {
            Some(engine.message.clone())
        },
        media_engine: Some(MediaEngineStatus {
            healthy: engine.healthy,
            ffmpeg_version: engine.ffmpeg_version,
            ffprobe_ok: engine.ffprobe_ok,
            videotoolbox_ok: engine.videotoolbox_ok,
            h264_encode_ok: engine.h264_encode_ok,
            message: engine.message,
        }),
        dropbox_connected: dropbox_probe.connected,
        nas_configured: !config.nas_root.trim().is_empty(),
        nas_available: {
            let avail = drive_monitor::nas_available(&config.nas_root);
            if !avail && !config.nas_root.trim().is_empty() {
                // Kick off a background auto-mount so the next poll picks it up.
                let cfg = config.clone();
                std::thread::spawn(move || {
                    drive_monitor::auto_mount_nas(&cfg);
                });
            }
            avail
        },
    })
}

#[tauri::command]
pub fn inspect_volume(app: AppHandle, mount_path: String) -> Result<DetectedVolume, String> {
    let state = state(&app);
    let config = state.config.read().clone();
    let volumes = drive_monitor::list_volumes(&config).map_err(|e| e.to_string())?;
    let mut vol = volumes
        .iter()
        .find(|v| v.mount_path == mount_path)
        .cloned()
        .ok_or_else(|| "Volume is not mounted".to_string())?;
    let guard = SourceGuard::new(&mount_path).map_err(|e| e.to_string())?;
    let files = media_scanner::scan_volume(&guard, &config).map_err(|e| e.to_string())?;
    let (count, bytes) = media_scanner::quick_totals(&files);
    vol.media_file_count = count;
    vol.media_bytes = bytes;
    vol.duration_ms = 0;
    let mut sessions = crate::services::session_grouper::group_by_top_folder(&files);
    {
        let db = state.db.lock();
        for session in &mut sessions {
            if let Ok(Some(name)) = db::previous_show_for_prefix(&db, &session.id) {
                session.already_ingested = true;
                session.previous_show_name = Some(name);
            }
        }
        if let Ok(vid) = db::upsert_volume(
            &db,
            &vol.volume_uuid,
            &vol.serial,
            &vol.name,
            vol.capacity_bytes as i64,
            &vol.protocol,
            &vol.media_name,
        ) {
            vol.duplicate = db::find_duplicate_for_volume(&db, vid).ok().flatten();
        }
    }
    vol.sessions = sessions;
    Ok(vol)
}

#[tauri::command]
pub fn submit_show(app: AppHandle, req: SubmitShowRequest) -> Result<IngestDetail, String> {
    let state = state(&app);
    require_media_engine(&state)?;
    let config = state.config.read().clone();
    let guard = SourceGuard::new(&req.mount_path).map_err(|e| e.to_string())?;

    let start_date = if !req.start_date.trim().is_empty() {
        req.start_date.trim().to_string()
    } else if !req.show_date.trim().is_empty() {
        req.show_date.trim().to_string()
    } else {
        String::new()
    };
    let end_date = if !req.end_date.trim().is_empty() {
        req.end_date.trim().to_string()
    } else {
        start_date.clone()
    };

    if req.existing_show_id.is_none() && (req.name.trim().is_empty() || start_date.is_empty()) {
        return Err("Show name and start date are required".into());
    }
    let vol = inspect_volume(app.clone(), req.mount_path.clone())?;
    if req.selected_prefixes.is_empty() && vol.sessions.len() > 1 {
        return Err("This drive has more than one folder of recordings. Select the folders for this show.".into());
    }
    let prefixes = if req.selected_prefixes.is_empty() {
        vol.sessions.iter().map(|s| s.id.clone()).collect::<Vec<_>>()
    } else {
        req.selected_prefixes.clone()
    };
    let selected_sessions: Vec<_> = vol
        .sessions
        .iter()
        .filter(|s| prefixes.iter().any(|p| p == &s.id))
        .cloned()
        .collect();
    let all_selected_already = !selected_sessions.is_empty()
        && selected_sessions.iter().all(|s| s.already_ingested);
    if all_selected_already && !req.acknowledge_duplicate {
        return Err(format!(
            "DUPLICATE:{}",
            serde_json::to_string(&vol.duplicate).unwrap_or_default()
        ));
    }

    let staging_root = state.paths.staging_root(&config.staging_root);
    // Staging must never land on the source SSD — even if Settings point there.
    guard
        .assert_not_write_target(&staging_root.join("probe.mp4"))
        .map_err(|e| e.to_string())?;

    let prefixes_json = serde_json::to_string(&prefixes).unwrap_or_else(|_| "[]".into());
    let ingest_id = {
        let db = state.db.lock();
        let volume_id = db::upsert_volume(
            &db,
            &vol.volume_uuid,
            &vol.serial,
            &vol.name,
            vol.capacity_bytes as i64,
            &vol.protocol,
            &vol.media_name,
        )
        .map_err(|e| e.to_string())?;

        let show_id = if let Some(existing) = req.existing_show_id {
            let show = db::load_show(&db, existing).map_err(|e| e.to_string())?;
            // Keep show calendar wide enough for this ingest's dates if provided.
            if !start_date.is_empty() {
                let start = if start_date < show.start_date {
                    start_date.as_str()
                } else {
                    show.start_date.as_str()
                };
                let end = if end_date > show.end_date {
                    end_date.as_str()
                } else {
                    show.end_date.as_str()
                };
                db::structure::ensure_days(&db, existing, start, end).map_err(|e| e.to_string())?;
            }
            existing
        } else {
            let name_normalized = naming_engine::normalize_show_name(&req.name);
            db::create_show(
                &db,
                req.name.trim(),
                &name_normalized,
                &start_date,
                &end_date,
                &req.client,
                &req.venue,
                &req.location,
                &req.technician,
                &req.notes,
            )
            .map_err(|e| e.to_string())?
        };

        let show = db::load_show(&db, show_id).map_err(|e| e.to_string())?;
        let staging = staging_root.join(format!(
            "{}_{}",
            show.name_normalized,
            show.start_date.replace('/', "-")
        ));
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        guard
            .assert_not_write_target(&staging.join("out.mp4"))
            .map_err(|e| e.to_string())?;

        db::create_ingest(
            &db,
            show_id,
            volume_id,
            &req.mount_path,
            &staging.to_string_lossy(),
            vol.duplicate.as_ref().map(|d| d.previous_ingest_id),
            req.acknowledge_duplicate,
            &prefixes_json,
            vol.volume_uuid.as_deref(),
        )
        .map_err(|e| e.to_string())?
    };
    analyze_ingest(&state, ingest_id).map_err(|e| e.to_string())?;
    load_ingest_detail(&state, ingest_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_shows(app: AppHandle) -> Result<Vec<ShowListItem>, String> {
    let state = state(&app);
    let db = state.db.lock();
    db::structure::list_shows(&db).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_show_health(app: AppHandle, show_id: i64) -> Result<ShowHealth, String> {
    let state = state(&app);
    let db = state.db.lock();
    db::structure::show_health(&db, show_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_ingest(app: AppHandle, ingest_id: i64) -> Result<IngestDetail, String> {
    load_ingest_detail(&state(&app), ingest_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_classifications(app: AppHandle) -> Vec<crate::models::Classification> {
    state(&app).config.read().classifications.clone()
}

#[tauri::command]
pub fn update_classification(
    app: AppHandle,
    recording_id: i64,
    classification: String,
    remember: bool,
) -> Result<(), String> {
    let state = state(&app);
    let id = crate::config::normalize_classification_id(&classification)
        .ok_or_else(|| "Enter a type such as CAM05, GFX, or AUDIO".to_string())?;
    {
        let mut cfg = state.config.write();
        cfg.ensure_classification(&id, Some(classification.trim()));
        let _ = cfg.save(&state.paths.config_path);
    }
    let mut db = state.db.lock();
    let tx = db.transaction().map_err(|e| e.to_string())?;
    db::update_classification(&tx, recording_id, &id, "technician").map_err(|e| e.to_string())?;
    crate::services::adaptive_classifier::record_feedback(&tx, recording_id, &id)
        .map_err(|e| e.to_string())?;
    if remember {
        let (rt, serial, channel) = db::source_file_for_recording(&tx, recording_id).map_err(|e| e.to_string())?;
        if let Some(rt) = rt {
            db::remember_profile(&tx, &rt, serial.as_deref(), channel.as_deref(), &id, None)
                .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn confirm_review(app: AppHandle, ingest_id: i64, acknowledge_space: bool) -> Result<IngestDetail, String> {
    let state = state(&app);
    require_media_engine(&state)?;
    let config = state.config.read().clone();
    {
        let db = state.db.lock();
        if db::unassigned_count(&db, ingest_id).map_err(|e| e.to_string())? > 0 {
            return Err("Assign a type to every recording before transcoding. UNKNOWN is not a delivery class.".into());
        }
        let staging = db::ingest_row(&db, ingest_id)
            .map_err(|e| e.to_string())?
            .2
            .unwrap_or_default();
        let space = space_check(&db, ingest_id, &config, Path::new(&staging)).map_err(|e| e.to_string())?;
        db::set_space(
            &db,
            ingest_id,
            space.estimated_output_bytes as i64,
            space.staging_free_bytes as i64,
            space.nas_free_bytes.map(|v| v as i64),
            space.warning,
        )
        .map_err(|e| e.to_string())?;
        if space.staging_insufficient {
            return Err(format!(
                "REFUSE:Local staging cannot hold the estimated outputs (need ~{}, {} free). Choose a dedicated staging volume in Settings.",
                crate::human_bytes_pub(space.required_bytes),
                crate::human_bytes_pub(space.staging_free_bytes)
            ));
        }
        if space.warning && !acknowledge_space {
            return Err(format!("SPACE:{}", space.message));
        }
        if acknowledge_space {
            db::ack_space(&db, ingest_id).map_err(|e| e.to_string())?;
        }
        let recs = db::load_recordings(&db, ingest_id).map_err(|e| e.to_string())?;
        let inputs: Vec<naming_engine::NamingInput> = recs
            .iter()
            .map(|r| {
                let session_title = r
                    .session_title
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| db::recording_session_title(&db, r.id).ok());
                naming_engine::NamingInput {
                    classification: r.classification.clone(),
                    session_title,
                    room_name: r.room_name.clone(),
                    day_date: r.day_date.clone(),
                }
            })
            .collect();
        let show = db::ingest_show_id(&db, ingest_id)
            .ok()
            .flatten()
            .and_then(|id| db::load_show(&db, id).ok())
            .ok_or_else(|| "Show information is missing".to_string())?;
        let stems = naming_engine::assign_sequence_stems(
            &config,
            &show.name_normalized,
            &show.show_date,
            &inputs,
        );
        for (rec, (seq, stem)) in recs.iter().zip(stems) {
            if stem.contains('{') {
                return Err(format!(
                    "Output name still has an unreplaced token ({stem}). Check the filename template in Settings."
                ));
            }
            db::set_output_stem(&db, rec.id, seq, &stem).map_err(|e| e.to_string())?;
            db::create_pipeline_tasks(&db, ingest_id, rec.id).map_err(|e| e.to_string())?;
        }
        db::set_ingest_status(&db, ingest_id, "Queued", None).map_err(|e| e.to_string())?;
    }
    state.control.set_paused(false);
    state.wake();
    load_ingest_detail(&state, ingest_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pause_ingest(app: AppHandle, ingest_id: i64) -> Result<(), String> {
    let state = state(&app);
    // Per-ingest pause only — do not freeze the whole compressor for other shows.
    let db = state.db.lock();
    db::set_ingest_status(&db, ingest_id, "Paused", None).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub fn resume_ingest(app: AppHandle, ingest_id: i64) -> Result<(), String> {
    let state = state(&app);
    state.control.set_paused(false);
    let db = state.db.lock();
    db::set_ingest_status(&db, ingest_id, "Queued", None).map_err(|e| e.to_string())?;
    state.wake();
    Ok(())
}

#[tauri::command]
pub fn cancel_recording(app: AppHandle, recording_id: i64) -> Result<(), String> {
    state(&app).control.request_cancel(recording_id);
    Ok(())
}

#[tauri::command]
pub fn retry_task(app: AppHandle, task_id: i64) -> Result<(), String> {
    let state = state(&app);
    let db = state.db.lock();
    db::retry_task(&db, task_id).map_err(|e| e.to_string())?;
    state.wake();
    Ok(())
}

#[tauri::command]
pub fn preview_frames(app: AppHandle, source_file_id: i64, ingest_id: i64) -> Result<Vec<PreviewFrame>, String> {
    let state = state(&app);
    let config = state.config.read().clone();
    let ffmpeg_bin = ffmpeg::ffmpeg_path(&config, &state.paths).map_err(|e| e.to_string())?;
    let (path, duration) = {
        let db = state.db.lock();
        db::source_file_path(&db, source_file_id).map_err(|e| e.to_string())?
    };
    let mount = {
        let db = state.db.lock();
        db::ingest_row(&db, ingest_id)
            .map_err(|e| e.to_string())?
            .1
            .ok_or_else(|| "source volume missing".to_string())?
    };
    let guard = SourceGuard::new(&mount).map_err(|e| e.to_string())?;
    let dest = state.paths.previews.join(format!("src-{source_file_id}"));
    let frames = transcode_engine::extract_preview_jpegs(&ffmpeg_bin, &guard, Path::new(&path), &dest, duration)
        .map_err(|e| e.to_string())?;
    encode_preview_frames(frames)
}

#[tauri::command]
pub fn preview_volume_file(
    app: AppHandle,
    mount_path: String,
    relative_path: String,
) -> Result<Vec<PreviewFrame>, String> {
    let state = state(&app);
    let config = state.config.read().clone();
    let ffmpeg_bin = ffmpeg::ffmpeg_path(&config, &state.paths).map_err(|e| e.to_string())?;
    let ffprobe_bin = ffmpeg::ffprobe_path(&config, &state.paths).map_err(|e| e.to_string())?;
    let guard = SourceGuard::new(&mount_path).map_err(|e| e.to_string())?;
    let source = Path::new(&mount_path).join(&relative_path);
    let source = guard.assert_read_path(&source).map_err(|e| e.to_string())?;
    let duration = metadata_extractor::probe(&ffprobe_bin, &guard, &source)
        .map(|metadata| metadata.duration_ms)
        .unwrap_or(None);
    let key = hex::encode(Sha256::digest(
        format!("{mount_path}\0{relative_path}").as_bytes(),
    ));
    let dest = state.paths.previews.join(format!("drive-{}", &key[..16]));
    let frames = transcode_engine::extract_preview_jpegs(
        &ffmpeg_bin,
        &guard,
        &source,
        &dest,
        duration,
    )
    .map_err(|e| e.to_string())?;
    encode_preview_frames(frames)
}

fn encode_preview_frames(
    frames: Vec<(i64, std::path::PathBuf)>,
) -> Result<Vec<PreviewFrame>, String> {
    let mut out = Vec::new();
    for (ts, p) in frames {
        let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        out.push(PreviewFrame {
            timestamp_ms: ts,
            data_url: format!("data:image/jpeg;base64,{b64}"),
        });
    }
    Ok(out)
}

#[tauri::command]
pub fn dropbox_status(app: AppHandle) -> dropbox_delivery::DropboxProbe {
    let key = state(&app).config.read().dropbox_app_key.clone();
    dropbox_delivery::probe(&key)
}

#[tauri::command]
pub fn dropbox_connect(
    app: AppHandle,
    app_key: Option<String>,
    app_secret: Option<String>,
) -> Result<dropbox_delivery::DropboxProbe, String> {
    let state = state(&app);
    if let Some(key) = app_key.as_ref().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        let mut cfg = state.config.read().clone();
        cfg.dropbox_app_key = key;
        if let Some(secret) = app_secret.as_ref() {
            cfg.dropbox_app_secret = secret.trim().to_string();
        }
        cfg.save(&state.paths.config_path).map_err(|e| e.to_string())?;
        *state.config.write() = cfg;
    } else if let Some(secret) = app_secret.as_ref().map(|s| s.trim().to_string()) {
        let mut cfg = state.config.read().clone();
        cfg.dropbox_app_secret = secret;
        cfg.save(&state.paths.config_path).map_err(|e| e.to_string())?;
        *state.config.write() = cfg;
    }
    let key = state.config.read().dropbox_app_key.clone();
    let secret = {
        let s = app_secret
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| state.config.read().dropbox_app_secret.clone());
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    };
    let handle = app.clone();
    dropbox_delivery::connect(&key, secret.as_deref(), |url| {
        // Prefer macOS `open` so Dropbox always hits the system browser, not a webview.
        let opened = std::process::Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !opened {
            handle
                .opener()
                .open_url(url, None::<&str>)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(dropbox_delivery::probe(&key))
}

#[tauri::command]
pub fn dropbox_disconnect(app: AppHandle) -> dropbox_delivery::DropboxProbe {
    dropbox_delivery::disconnect();
    let key = state(&app).config.read().dropbox_app_key.clone();
    dropbox_delivery::probe(&key)
}

#[tauri::command]
pub fn test_nas(app: AppHandle, nas_root: Option<String>) -> crate::delivery::nas::NasProbe {
    let configured = nas_root
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state(&app).config.read().nas_root.clone());
    crate::delivery::nas::probe(&configured)
}

#[tauri::command]
pub fn list_mounted_shares() -> Vec<crate::services::drive_monitor::MountedShare> {
    crate::services::drive_monitor::list_mounted_shares()
}

#[tauri::command]
pub fn list_smb_servers() -> Vec<crate::services::drive_monitor::NetworkServer> {
    crate::services::drive_monitor::list_smb_servers()
}

/// Opens Finder's Connect to Server flow so the technician can mount the NAS.
#[tauri::command]
pub fn open_connect_to_server() -> Result<(), String> {
    // `smb://` alone asks Finder to start a network connection without touching hung mounts.
    let status = std::process::Command::new("/usr/bin/open")
        .arg("smb://")
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        return Ok(());
    }
    let status = std::process::Command::new("/usr/bin/osascript")
        .args([
            "-e",
            r#"tell application "Finder" to activate"#,
            "-e",
            r#"tell application "System Events" to keystroke "k" using command down"#,
        ])
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(
            "Could not open Connect to Server. In Finder choose Go → Connect to Server (⌘K), mount the share, then Refresh mounts."
                .into(),
        );
    }
    Ok(())
}

/// Asks macOS/Finder to mount an smb://, afp://, or nfs:// URL.
#[tauri::command]
pub fn mount_network_url(url: String) -> Result<String, String> {
    let url = url.trim().to_string();
    if url.is_empty() {
        return Err("Enter a server URL such as smb://nas.local/Shows".into());
    }
    let normalized = if url.contains("://") {
        url
    } else if url.starts_with("//") {
        format!("smb:{url}")
    } else {
        format!("smb://{url}")
    };
    let lower = normalized.to_lowercase();
    if !(lower.starts_with("smb://") || lower.starts_with("afp://") || lower.starts_with("nfs://")) {
        return Err("URL must start with smb://, afp://, or nfs://".into());
    }
    std::process::Command::new("/usr/bin/open")
        .arg(&normalized)
        .status()
        .map_err(|e| e.to_string())?;
    // Give Finder a moment, then report what we see.
    std::thread::sleep(std::time::Duration::from_secs(2));
    let shares = crate::services::drive_monitor::list_mounted_shares();
    let network: Vec<_> = shares.into_iter().filter(|s| s.is_network).collect();
    if network.is_empty() {
        Ok(format!(
            "Opened {normalized} in Finder. Sign in if asked, wait until the share appears under Locations, then click Refresh mounts."
        ))
    } else {
        Ok(format!(
            "Mounted shares now visible: {}",
            network
                .iter()
                .map(|s| s.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }
}

#[tauri::command]
pub fn test_dropbox(app: AppHandle) -> dropbox_delivery::DropboxProbe {
    let key = state(&app).config.read().dropbox_app_key.clone();
    dropbox_delivery::probe(&key)
}

#[tauri::command]
pub fn pick_directory(_app: AppHandle) -> Result<Option<String>, String> {
    // Intentionally disabled. macOS NSOpenPanel / folder pickers beachball when a
    // network volume under /Volumes is stalled. Use mounted-share buttons + typed paths.
    Err(
        "The Mac file picker is disabled in LEMG Records because it freezes on network NAS volumes. Type the path or pick a mounted share in Settings."
            .into(),
    )
}

#[tauri::command]
pub fn clear_recents(app: AppHandle) -> Result<u64, String> {
    let state = state(&app);
    let db = state.db.lock();
    db::clear_recent_ingests(&db).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn active_ingests(app: AppHandle) -> Result<Vec<i64>, String> {
    let state = state(&app);
    let db = state.db.lock();
    db::active_ingest_ids(&db).map_err(|e| e.to_string())
}
