use crate::config::AppConfig;
use crate::db;
use crate::delivery::{dropbox as dropbox_delivery, nas as nas_delivery};
use crate::guard::SourceGuard;
use crate::models::TaskProgressEvent;
use crate::pipeline::{manifest_service, transcode_engine, verification_engine};
use crate::services::ffmpeg;
use crate::services::{drive_monitor, power};
use crate::state::AppState;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

pub fn worker_loop(app: AppHandle, wake_rx: Receiver<()>, state: Arc<AppState>) {
    loop {
        let _ = wake_rx.recv_timeout(Duration::from_millis(750));
        if state.control.is_paused() {
            power::allow_sleep();
            continue;
        }
        let mut ingest_ids = {
            let db = state.db.lock();
            db::active_ingest_ids(&db).unwrap_or_default()
        };
        // Newest first so a freshly started show is not starved by an older backlog.
        ingest_ids.sort_by(|a, b| b.cmp(a));

        let has_work = !ingest_ids.is_empty();
        if has_work {
            power::ensure_awake();
        } else {
            power::allow_sleep();
        }

        // One heavy unit per wake cycle, in priority order: transcode → verify → nas → dropbox.
        let mut worked = false;
        for &ingest_id in &ingest_ids {
            if state.control.is_paused() {
                break;
            }
            if ingest_is_paused(&state, ingest_id) {
                continue;
            }
            match try_transcode(&app, &state, ingest_id) {
                Ok(true) => {
                    worked = true;
                    break;
                }
                Ok(false) => {}
                Err(e) => {
                    log::error!("ingest {ingest_id} transcode error: {e}");
                    let db = state.db.lock();
                    let _ = db::set_ingest_status(&db, ingest_id, "Failed", Some(&e.to_string()));
                }
            }
        }
        if !worked {
            for &ingest_id in &ingest_ids {
                if state.control.is_paused() || ingest_is_paused(&state, ingest_id) {
                    continue;
                }
                match try_verify(&app, &state, ingest_id) {
                    Ok(true) => {
                        worked = true;
                        break;
                    }
                    Ok(false) => {}
                    Err(e) => log::error!("ingest {ingest_id} verify error: {e}"),
                }
            }
        }
        // NAS and Dropbox are independent I/O paths (local network vs internet).
        // Try both in the same cycle so one doesn't block the other.
        if !worked {
            let mut did_nas = false;
            let mut did_dropbox = false;
            for &ingest_id in &ingest_ids {
                if state.control.is_paused() || ingest_is_paused(&state, ingest_id) {
                    continue;
                }
                if !did_nas {
                    match try_nas(&app, &state, ingest_id) {
                        Ok(true) => {
                            did_nas = true;
                            worked = true;
                        }
                        Ok(false) => {}
                        Err(e) => log::error!("ingest {ingest_id} nas error: {e}"),
                    }
                }
                if !did_dropbox {
                    match try_dropbox(&app, &state, ingest_id) {
                        Ok(true) => {
                            did_dropbox = true;
                            worked = true;
                        }
                        Ok(false) => {}
                        Err(e) => log::error!("ingest {ingest_id} dropbox error: {e}"),
                    }
                }
                if did_nas && did_dropbox {
                    break;
                }
            }
        }

        for &ingest_id in &ingest_ids {
            let _ = refresh_ingest_status(&state, ingest_id);
            let _ = app.emit("ingest-updated", ingest_id);
            let db = state.db.lock();
            let config = state.config.read().clone();
            let _ = manifest_service::write_manifest(&db, ingest_id, &config);
        }
        let _ = worked;
    }
}

fn ingest_is_paused(state: &AppState, ingest_id: i64) -> bool {
    let db = state.db.lock();
    db::ingest_item(&db, ingest_id)
        .map(|i| i.status == "Paused")
        .unwrap_or(true)
}

/// Resolve the live mount path for an ingest, remounting by volume UUID when needed.
fn ensure_source_mount(state: &AppState, ingest_id: i64) -> anyhow::Result<String> {
    let (mount, uuid) = {
        let db = state.db.lock();
        let mount = db::ingest_row(&db, ingest_id)?.1;
        let uuid = db::ingest_volume_uuid(&db, ingest_id)?;
        (mount, uuid)
    };
    let Some(mount) = mount.filter(|m| !m.is_empty()) else {
        anyhow::bail!("source volume path missing");
    };
    if Path::new(&mount).exists() {
        return Ok(mount);
    }
    let config = state.config.read().clone();
    let Some(uuid) = uuid.filter(|u| !u.is_empty()) else {
        anyhow::bail!("source media disconnected and volume UUID is unknown");
    };
    let Some(new_mount) = drive_monitor::find_mount_by_uuid(&config, &uuid) else {
        anyhow::bail!("source media disconnected; reconnect SSD (uuid {uuid})");
    };
    {
        let db = state.db.lock();
        db::remount_ingest_paths(&db, ingest_id, &new_mount)?;
    }
    log::info!("ingest {ingest_id} remounted by UUID {uuid} → {new_mount}");
    Ok(new_mount)
}

fn emit_progress(app: &AppHandle, ingest_id: i64, recording_id: i64, stage: &str, status: &str, percent: f64, rate: Option<f64>, eta: Option<i64>) {
    let _ = app.emit(
        "task-progress",
        TaskProgressEvent {
            ingest_id,
            recording_id,
            stage: stage.into(),
            status: status.into(),
            percent,
            rate_bps: rate,
            eta_seconds: eta,
        },
    );
}

fn try_transcode(app: &AppHandle, state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<bool> {
    let status = {
        let db = state.db.lock();
        db::ingest_item(&db, ingest_id)?.status
    };
    if !matches!(
        status.as_str(),
        "Queued" | "Transcoding" | "Verifying" | "Delivering" | "Waiting for NAS" | "Waiting for Dropbox" | "Waiting for source" | "Failed"
    ) {
        return Ok(false);
    }
    let (task_id, recording_id) = {
        let db = state.db.lock();
        match db::next_task(&db, ingest_id, "transcode", &["Queued", "Waiting for source"])? {
            Some(v) => v,
            None => return Ok(false),
        }
    };
    let config = state.config.read().clone();
    let ffmpeg_bin = ffmpeg::ffmpeg_path(&config, &state.paths)?;
    let staging = {
        let db = state.db.lock();
        db::ingest_row(&db, ingest_id)?.2.unwrap_or_default()
    };
    let stem = {
        let db = state.db.lock();
        db::recording_source(&db, recording_id)?
            .3
            .ok_or_else(|| anyhow::anyhow!("recording is missing an output name"))?
    };
    let mount = match ensure_source_mount(state, ingest_id) {
        Ok(m) => m,
        Err(e) => {
            let db = state.db.lock();
            db::update_task(
                &db,
                task_id,
                "Waiting for source",
                0.0,
                None,
                None,
                Some(&format!("{e}. Reconnect this SSD to resume.")),
                None,
                None,
                None,
            )?;
            db::set_ingest_status(
                &db,
                ingest_id,
                "Waiting for source",
                Some("Source media disconnected"),
            )?;
            return Ok(true);
        }
    };
    // Refresh source path after possible remount.
    let (source, duration_ms, audio_ch, stem2, _ing, _class, _codec) = {
        let db = state.db.lock();
        db::recording_source(&db, recording_id)?
    };
    let stem = stem2.unwrap_or(stem);
    let guard = SourceGuard::new(&mount)?;
    let dest_dir = Path::new(&staging);
    std::fs::create_dir_all(dest_dir)?;
    let preferred = dest_dir.join(format!("{stem}.mp4"));
    let partial = preferred.with_extension("partial.mp4");
    if preferred.exists() {
        // Stable work ID: reuse the same stem file; verify stage will gate integrity.
        let filename = preferred
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("output.mp4")
            .to_string();
        let db = state.db.lock();
        db::upsert_output(
            &db,
            recording_id,
            &preferred.to_string_lossy(),
            &filename,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )?;
        db::update_task(&db, task_id, "Delivered", 100.0, None, Some(0), None, None, None, None)?;
        return Ok(true);
    }
    // Never invent stem_002.mp4 on retry — that duplicates backups.
    if partial.exists() {
        let _ = std::fs::remove_file(&partial);
    }
    let dest = preferred.clone();
    guard.assert_not_write_target(&dest)?;
    guard.assert_not_write_target(&partial)?;

    {
        let db = state.db.lock();
        db::bump_attempt(&db, task_id)?;
        db::update_task(&db, task_id, "Transcoding", 0.0, None, None, None, None, None, None)?;
        db::set_ingest_status(&db, ingest_id, "Transcoding", None)?;
    }
    emit_progress(app, ingest_id, recording_id, "transcode", "Transcoding", 0.0, None, None);

    if state.control.take_cancel(recording_id) {
        let db = state.db.lock();
        db::update_task(&db, task_id, "Failed", 0.0, None, None, Some("Cancelled"), None, None, None)?;
        return Ok(true);
    }

    let interlaced = {
        let db = state.db.lock();
        db::recording_is_interlaced(&db, recording_id)
    };
    let control = state.control.clone();
    let app2 = app.clone();
    let result = transcode_engine::transcode_file(
        &ffmpeg_bin,
        &guard,
        Path::new(&source),
        &dest,
        &config,
        audio_ch.unwrap_or(0) > 0,
        audio_ch,
        interlaced,
        &control,
        recording_id,
        duration_ms,
        |pct, rate, eta| {
            let db = state.db.lock();
            let _ = db::update_task(&db, task_id, "Transcoding", pct, rate, eta, None, None, None, None);
            emit_progress(&app2, ingest_id, recording_id, "transcode", "Transcoding", pct, rate, eta);
        },
    );

    match result {
        Ok(out) => {
            let filename = out
                .output_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("output.mp4")
                .to_string();
            let db = state.db.lock();
            db::upsert_output(
                &db,
                recording_id,
                &out.output_path.to_string_lossy(),
                &filename,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )?;
            db::update_task(&db, task_id, "Delivered", 100.0, None, Some(0), None, None, None, None)?;
        }
        Err(e) => {
            let msg = e.to_string();
            let waiting = !Path::new(&mount).exists()
                || msg.to_lowercase().contains("no such file")
                || msg.to_lowercase().contains("input/output error");
            let db = state.db.lock();
            let status = if msg.contains("paused") {
                "Queued"
            } else if waiting {
                "Waiting for source"
            } else {
                "Failed"
            };
            let err = if waiting {
                "Source media disconnected. Reconnect this SSD to resume."
            } else {
                msg.as_str()
            };
            db::update_task(&db, task_id, status, 0.0, None, None, Some(err), None, None, None)?;
            if waiting {
                let _ = db::set_ingest_status(
                    &db,
                    ingest_id,
                    "Waiting for source",
                    Some("Source media disconnected"),
                );
            }
        }
    }
    Ok(true)
}

fn try_verify(app: &AppHandle, state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<bool> {
    let status = {
        let db = state.db.lock();
        db::ingest_item(&db, ingest_id)?.status
    };
    if !matches!(
        status.as_str(),
        "Queued" | "Transcoding" | "Verifying" | "Delivering" | "Waiting for NAS" | "Waiting for Dropbox" | "Waiting for source" | "Failed"
    ) {
        return Ok(false);
    }
    let candidates = {
        let db = state.db.lock();
        let ids = db::recording_ids(&db, ingest_id)?;
        ids.into_iter()
            .filter_map(|rid| {
                let t = db::task_status(&db, rid, "transcode").ok()?;
                let v = db::task_status(&db, rid, "verify").ok()?;
                if t == "Delivered" && v == "Queued" {
                    Some(rid)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    if candidates.is_empty() {
        return Ok(false);
    }
    let recording_id = candidates[0];
    let config = state.config.read().clone();
    let ffprobe = ffmpeg::ffprobe_path(&config, &state.paths)?;
    let ffmpeg_bin = ffmpeg::ffmpeg_path(&config, &state.paths)?;
    let task_id = {
        let db = state.db.lock();
        db::task_id(&db, recording_id, "verify")?
    };
    let output = {
        let db = state.db.lock();
        db::output_for(&db, recording_id)?
    };
    let Some((path, filename, _, _)) = output else {
        let db = state.db.lock();
        db::update_task(&db, task_id, "Failed", 0.0, None, None, Some("No staging output to verify"), None, None, None)?;
        return Ok(true);
    };
    let mount = {
        let db = state.db.lock();
        db::ingest_row(&db, ingest_id)?.1
    };
    let Some(mount) = mount else {
        anyhow::bail!("source volume path missing");
    };
    let guard = SourceGuard::new(&mount)?;
    let partial = Path::new(&path);
    guard.assert_not_write_target(partial)?;
    let final_path = final_output_path(partial);
    guard.assert_not_write_target(&final_path)?;
    let (source_dur, audio_ch) = {
        let db = state.db.lock();
        let src = db::recording_source(&db, recording_id)?;
        (src.1, src.2)
    };
    {
        let db = state.db.lock();
        db::bump_attempt(&db, task_id)?;
        db::update_task(&db, task_id, "Verifying", 0.0, None, None, None, None, None, None)?;
        db::set_ingest_status(&db, ingest_id, "Verifying", None)?;
    }
    emit_progress(app, ingest_id, recording_id, "verify", "Verifying", 10.0, None, None);
    match verification_engine::verify_output(
        &ffprobe,
        Some(&ffmpeg_bin),
        Path::new(&path),
        source_dur,
        &config,
        audio_ch.unwrap_or(0) > 0,
    ) {
        Ok(v) => {
            if final_path.exists() {
                std::fs::remove_file(&final_path)?;
            }
            std::fs::rename(partial, &final_path)?;
            let filename = final_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&filename)
                .to_string();
            let db = state.db.lock();
            db::upsert_output(
                &db,
                recording_id,
                &final_path.to_string_lossy(),
                &filename,
                Some(&v.sha256),
                Some(&v.codec),
                Some(v.width),
                Some(v.height),
                Some(v.duration_ms),
                Some(v.size_bytes as i64),
                Some(v.has_audio),
                Some(&db::now()),
            )?;
            db::update_task(&db, task_id, "Delivered", 100.0, None, Some(0), None, None, None, None)?;
            drop(db);
            let preview = crate::services::naming_engine::staging_preview_path(&final_path);
            if let Err(e) = transcode_engine::extract_export_preview(&ffmpeg_bin, &final_path, &preview) {
                log::warn!("export preview not created for {}: {e}", final_path.display());
            }
        }
        Err(e) => {
            let db = state.db.lock();
            db::update_task(&db, task_id, "Failed", 0.0, None, None, Some(&e.to_string()), None, None, None)?;
        }
    }
    Ok(true)
}

fn try_nas(app: &AppHandle, state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<bool> {
    let status = {
        let db = state.db.lock();
        db::ingest_item(&db, ingest_id)?.status
    };
    if !matches!(
        status.as_str(),
        "Queued" | "Transcoding" | "Verifying" | "Delivering" | "Waiting for NAS" | "Waiting for Dropbox" | "Waiting for source" | "Failed"
    ) {
        return Ok(false);
    }
    let recording_id = {
        let db = state.db.lock();
        let ids = db::recording_ids(&db, ingest_id)?;
        ids.into_iter().find(|rid| {
            db::task_status(&db, *rid, "verify").ok() == Some("Delivered".into())
                && matches!(
                    db::task_status(&db, *rid, "nas").ok().as_deref(),
                    Some("Queued" | "Waiting for NAS")
                )
        })
    };
    let Some(recording_id) = recording_id else {
        return Ok(false);
    };
    let config = state.config.read().clone();
    let task_id = {
        let db = state.db.lock();
        db::task_id(&db, recording_id, "nas")?
    };
    if config.nas_root.trim().is_empty() || !crate::services::drive_monitor::nas_available(&config.nas_root) {
        // Try auto-mounting the NAS before giving up.
        if !config.nas_root.trim().is_empty() {
            crate::services::drive_monitor::auto_mount_nas(&config);
        }
        if config.nas_root.trim().is_empty() || !crate::services::drive_monitor::nas_available(&config.nas_root) {
            let db = state.db.lock();
            db::update_task(&db, task_id, "Waiting for NAS", 0.0, None, None, Some("NAS is not mounted or not configured"), None, None, None)?;
            db::set_ingest_status(&db, ingest_id, "Waiting for NAS", None)?;
            return Ok(true);
        }
    }
    let output = {
        let db = state.db.lock();
        db::output_for(&db, recording_id)?
    };
    let Some((staging_path, filename, sha, _)) = output else {
        return Ok(false);
    };
    let (show_name, _, show_date, _) = {
        let db = state.db.lock();
        db::ingest_context(&db, ingest_id)?
    };
    let class = {
        let db = state.db.lock();
        db::recording_source(&db, recording_id)?.5.unwrap_or_else(|| "ISO".into())
    };
    let session = {
        let db = state.db.lock();
        db::recording_session_title(&db, recording_id)?
    };
    let dest = nas_delivery::nas_destination(&config, &show_name, &show_date, &session, &class, &filename);
    let mount = {
        let db = state.db.lock();
        db::ingest_row(&db, ingest_id)?.1.unwrap_or_default()
    };
    if !mount.is_empty() {
        crate::guard::assert_write_allowed(Path::new(&mount), &dest)?;
    }
    {
        let db = state.db.lock();
        db::bump_attempt(&db, task_id)?;
        db::update_task(&db, task_id, "Copying to NAS", 0.0, None, None, None, None, None, None)?;
        db::set_ingest_status(&db, ingest_id, "Delivering", None)?;
    }
    let app2 = app.clone();
    match nas_delivery::copy_to_nas(
        &config,
        Path::new(&staging_path),
        &dest,
        sha.as_deref(),
        Path::new(&mount),
        |done, total, pct| {
        let db = state.db.lock();
        let _ = db::update_task(&db, task_id, "Copying to NAS", pct, None, None, None, None, Some(done as i64), Some(total as i64));
        emit_progress(&app2, ingest_id, recording_id, "nas", "Copying to NAS", pct, None, None);
    }) {
        Ok((path, bytes, ok)) => {
            {
                let db = state.db.lock();
                db::insert_receipt(&db, recording_id, "nas", &path.to_string_lossy(), bytes as i64, ok)?;
                db::update_task(&db, task_id, "Delivered", 100.0, None, Some(0), None, None, None, None)?;
            }
            if let Err(e) = deliver_export_preview_nas(state, &config, Path::new(&staging_path), &path) {
                log::warn!("NAS preview delivery failed: {e}");
            }
        }
        Err(e) => {
            let msg = e.to_string();
            let waiting = msg.contains("unavailable")
                || msg.contains("not mounted")
                || msg.contains("not configured")
                || msg.contains("not writable")
                || msg.contains("NAS root is not configured");
            let db = state.db.lock();
            db::update_task(
                &db,
                task_id,
                if waiting { "Waiting for NAS" } else { "Failed" },
                0.0,
                None,
                None,
                Some(&msg),
                None,
                None,
                None,
            )?;
        }
    }
    Ok(true)
}

fn try_dropbox(app: &AppHandle, state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<bool> {
    let status = {
        let db = state.db.lock();
        db::ingest_item(&db, ingest_id)?.status
    };
    if !matches!(
        status.as_str(),
        "Queued" | "Transcoding" | "Verifying" | "Delivering" | "Waiting for NAS" | "Waiting for Dropbox" | "Waiting for source" | "Failed"
    ) {
        return Ok(false);
    }
    let recording_id = {
        let db = state.db.lock();
        let ids = db::recording_ids(&db, ingest_id)?;
        ids.into_iter().find(|rid| {
            db::task_status(&db, *rid, "verify").ok() == Some("Delivered".into())
                && matches!(
                    db::task_status(&db, *rid, "dropbox").ok().as_deref(),
                    Some("Queued" | "Waiting for Dropbox")
                )
        })
    };
    let Some(recording_id) = recording_id else {
        return Ok(false);
    };
    let config = state.config.read().clone();
    let task_id = {
        let db = state.db.lock();
        db::task_id(&db, recording_id, "dropbox")?
    };
    if config.dropbox_app_key.trim().is_empty() || !dropbox_delivery::is_connected() {
        let db = state.db.lock();
        db::update_task(&db, task_id, "Waiting for Dropbox", 0.0, None, None, Some("Connect Dropbox in Settings"), None, None, None)?;
        return Ok(true);
    }
    let output = {
        let db = state.db.lock();
        db::output_for(&db, recording_id)?
    };
    let Some((staging_path, filename, _, _)) = output else {
        return Ok(false);
    };
    let (show_name, _, show_date, _) = {
        let db = state.db.lock();
        db::ingest_context(&db, ingest_id)?
    };
    let class = {
        let db = state.db.lock();
        db::recording_source(&db, recording_id)?.5.unwrap_or_else(|| "ISO".into())
    };
    let session = {
        let db = state.db.lock();
        db::recording_session_title(&db, recording_id)?
    };
    let folder = config.folder_for_type(&class);
    let dest = dropbox_delivery::dropbox_path(
        &config.dropbox_folder_template,
        &show_name,
        &show_date,
        &session,
        &folder,
        &filename,
    );
    let checkpoint = {
        let db = state.db.lock();
        db::checkpoint(&db, task_id)?
            .and_then(|s| serde_json::from_str(&s).ok())
    };
    {
        let db = state.db.lock();
        db::bump_attempt(&db, task_id)?;
        db::update_task(&db, task_id, "Uploading", 0.0, None, None, None, None, None, None)?;
        db::set_ingest_status(&db, ingest_id, "Delivering", None)?;
    }
    let app2 = app.clone();
    match dropbox_delivery::upload_file(&config.dropbox_app_key, Path::new(&staging_path), &dest, checkpoint, |done, total, pct, ck| {
        let db = state.db.lock();
        let _ = db::update_task(&db, task_id, "Uploading", pct, None, None, None, ck.as_deref(), Some(done as i64), Some(total as i64));
        emit_progress(&app2, ingest_id, recording_id, "dropbox", "Uploading", pct, None, None);
    }) {
        Ok((bytes, _, meta)) => {
            {
                let db = state.db.lock();
                let verified = meta.size == bytes && meta.content_hash.is_some();
                db::insert_receipt(
                    &db,
                    recording_id,
                    "dropbox",
                    &meta.path,
                    bytes as i64,
                    verified,
                )?;
                if verified {
                    db::update_task(&db, task_id, "Delivered", 100.0, None, Some(0), None, None, None, None)?;
                } else {
                    db::update_task(
                        &db,
                        task_id,
                        "Failed",
                        0.0,
                        None,
                        None,
                        Some("Dropbox upload finished but remote verification failed (size or content_hash)"),
                        None,
                        None,
                        None,
                    )?;
                }
            }
            if let Err(e) = deliver_export_preview_dropbox(
                state,
                &config,
                Path::new(&staging_path),
                &dest,
            ) {
                log::warn!("Dropbox preview delivery failed: {e}");
            }
        }
        Err(e) => {
            let msg = e.to_string();
            let waiting = msg.contains("not connected")
                || msg.contains("Reconnect")
                || msg.contains("auth")
                || msg.contains("Dropbox network error")
                || msg.to_lowercase().contains("timed out")
                || msg.to_lowercase().contains("timeout")
                || msg.to_lowercase().contains("connection")
                || msg.to_lowercase().contains("network")
                || msg.to_lowercase().contains("offline")
                || msg.contains("dns");
            let db = state.db.lock();
            db::update_task(
                &db,
                task_id,
                if waiting { "Waiting for Dropbox" } else { "Failed" },
                0.0,
                None,
                None,
                Some(&msg),
                None,
                None,
                None,
            )?;
        }
    }
    Ok(true)
}

fn refresh_ingest_status(state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<()> {
    let db = state.db.lock();
    // NAS and Dropbox are independent destinations. An ingest is "Delivered"
    // only when every destination that has tasks is done. Waiting for Dropbox
    // after NAS success is not a failure.
    if db::all_delivered(&db, ingest_id)? {
        db::set_ingest_status(&db, ingest_id, "Delivered", None)?;
        return Ok(());
    }
    if db::has_failed(&db, ingest_id)? {
        db::set_ingest_status(&db, ingest_id, "Failed", None)?;
        return Ok(());
    }
    if db::waiting_nas(&db, ingest_id)? {
        db::set_ingest_status(&db, ingest_id, "Waiting for NAS", None)?;
        return Ok(());
    }
    if db::all_nas_delivered(&db, ingest_id)? && db::waiting_dropbox(&db, ingest_id)? {
        db::set_ingest_status(&db, ingest_id, "Waiting for Dropbox", None)?;
        return Ok(());
    }
    if db::all_nas_delivered(&db, ingest_id)? && !db::all_dropbox_delivered(&db, ingest_id)? {
        db::set_ingest_status(&db, ingest_id, "Waiting for Dropbox", None)?;
        return Ok(());
    }
    Ok(())
}

fn ensure_staging_preview(state: &Arc<AppState>, config: &AppConfig, staging_video: &Path) -> anyhow::Result<PathBuf> {
    let preview = crate::services::naming_engine::staging_preview_path(staging_video);
    if preview.exists() && preview.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(preview);
    }
    let ffmpeg_bin = ffmpeg::ffmpeg_path(config, &state.paths)?;
    transcode_engine::extract_export_preview(&ffmpeg_bin, staging_video, &preview)
}

fn deliver_export_preview_nas(
    state: &Arc<AppState>,
    config: &AppConfig,
    staging_video: &Path,
    nas_video: &Path,
) -> anyhow::Result<()> {
    let preview = ensure_staging_preview(state, config, staging_video)?;
    let dest = crate::services::naming_engine::preview_beside_video(nas_video);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::copy(&preview, &dest)?;
    log::info!("NAS preview → {}", dest.display());
    Ok(())
}

fn deliver_export_preview_dropbox(
    state: &Arc<AppState>,
    config: &AppConfig,
    staging_video: &Path,
    dropbox_video: &str,
) -> anyhow::Result<()> {
    let preview = ensure_staging_preview(state, config, staging_video)?;
    let video_path = Path::new(dropbox_video);
    let dest = crate::services::naming_engine::preview_beside_video(video_path);
    let dest_str = dest.to_string_lossy().replace('\\', "/");
    dropbox_delivery::upload_file(
        &config.dropbox_app_key,
        &preview,
        &dest_str,
        None,
        |_, _, _, _| {},
    )?;
    log::info!("Dropbox preview → {dest_str}");
    Ok(())
}

fn final_output_path(partial: &Path) -> PathBuf {
    let name = partial
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output.partial.mp4");
    let final_name = name
        .strip_suffix(".partial.mp4")
        .map(|s| format!("{s}.mp4"))
        .or_else(|| name.strip_suffix(".partial").map(|s| s.to_string()))
        .unwrap_or_else(|| name.replace(".partial", ""));
    partial.with_file_name(final_name)
}

pub fn analyze_ingest(state: &Arc<AppState>, ingest_id: i64) -> anyhow::Result<()> {
    let config = state.config.read().clone();
    let ffprobe = ffmpeg::ffprobe_path(&config, &state.paths)?;
    let ffmpeg_bin = ffmpeg::ffmpeg_path(&config, &state.paths)?;
    {
        let db = state.db.lock();
        db::set_ingest_status(&db, ingest_id, "Analyzing", None)?;
    }
    let mount = ensure_source_mount(state, ingest_id).map_err(|e| {
        anyhow::anyhow!("{e}. Reconnect the source SSD before analyzing.")
    })?;
    let guard = SourceGuard::new(&mount)?;
    let files = crate::services::media_scanner::scan_volume(&guard, &config)?;
    let prefixes = {
        let db = state.db.lock();
        db::ingest_selected_prefixes(&db, ingest_id)?
    };
    let files: Vec<_> = if prefixes.is_empty() {
        files
    } else {
        files
            .into_iter()
            .filter(|f| {
                prefixes
                    .iter()
                    .any(|p| crate::services::session_grouper::belongs_to_prefix(&f.relative, p))
            })
            .collect()
    };
    if files.is_empty() {
        anyhow::bail!("No media files matched the folders selected for this show.");
    }
    let (show_id, start_date) = {
        let db = state.db.lock();
        let show_id = db::ingest_show_id(&db, ingest_id)?.ok_or_else(|| anyhow::anyhow!("ingest is missing a show"))?;
        let show = db::load_show(&db, show_id)?;
        db::structure::ensure_days(&db, show_id, &show.start_date, &show.end_date)?;
        (show_id, show.start_date)
    };
    for file in files {
        let meta = match crate::services::metadata_extractor::probe(&ffprobe, &guard, &file.path) {
            Ok(m) => m,
            Err(e) => {
                let msg = e.to_string().to_lowercase();
                if msg.contains("no such file")
                    || msg.contains("input/output error")
                    || !Path::new(&mount).exists()
                {
                    anyhow::bail!("source media disconnected during ffprobe");
                }
                log::warn!("probe failed for {}: {e}", file.path.display());
                Default::default()
            }
        };
        let health = verification_engine::probe_source_health(&ffprobe, &ffmpeg_bin, &file.path)?;
        let fatal = health.iter().any(|w| {
            let l = w.to_ascii_lowercase();
            l.contains("ffprobe failed")
                || l.contains("decode sample reported errors")
                || l.contains("corrupt")
                || l.contains("damaged")
        });
        if fatal {
            anyhow::bail!(
                "SOURCE HEALTH FAILED for {}: {}",
                file.path.display(),
                health.join("; ")
            );
        }
        let fp = crate::services::metadata_extractor::fingerprint(&guard, &file.path, file.size_bytes, meta.duration_ms).ok();
        let ctx = crate::recorders::ProbeContext {
            relative_path: &file.relative,
            filename: file.path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            folder_names: crate::recorders::folder_names(&file.relative),
            size_bytes: file.size_bytes,
            meta: &meta,
        };
        let (detected, mut evidence) = crate::recorders::detect_best(&ctx);
        for w in &health {
            evidence.push(crate::models::Evidence {
                kind: "source_health".into(),
                detail: w.clone(),
            });
        }
        let mut classification: Option<String> = None;
        let mut confidence = 0.35f64;
        let mut classification_origin = "hint";
        let (rec_type, rec_serial, rec_channel) = if let Some(d) = detected {
            (Some(d.recorder_type.clone()), d.serial.clone(), d.channel.clone())
        } else {
            (None, None, None)
        };
        if let (Some(rt), serial, channel) = (&rec_type, rec_serial.as_deref(), rec_channel.as_deref()) {
            let db = state.db.lock();
            if let Some(mapped) = db::lookup_device_profile(&db, rt, serial, channel)? {
                classification = Some(mapped.clone());
                confidence = 0.94;
                classification_origin = "profile";
                evidence.push(crate::models::Evidence {
                    kind: "profile".into(),
                    detail: format!("Saved device profile maps this recorder to {mapped}"),
                });
            }
        }
        if classification.is_none() {
            let learned = {
                let db = state.db.lock();
                crate::services::adaptive_classifier::suggest(
                    &db,
                    &crate::services::adaptive_classifier::LearningContext {
                        relative_path: &file.relative,
                        filename: ctx.filename,
                        recorder_type: rec_type.as_deref(),
                        recorder_serial: rec_serial.as_deref(),
                        recorder_channel: rec_channel.as_deref(),
                    },
                )?
            };
            if let Some(learned) = learned {
                classification = Some(learned.classification.clone());
                confidence = learned.confidence;
                classification_origin = "learned";
                let reasons = if learned.reasons.is_empty() {
                    "matching prior corrections".to_string()
                } else {
                    learned.reasons.join(", ")
                };
                evidence.push(crate::models::Evidence {
                    kind: "learned".into(),
                    detail: format!(
                        "Learned from {} confirmed similar files ({reasons}) → {}",
                        learned.support, learned.classification
                    ),
                });
            }
        }
        if classification.is_none() {
            if let Some(ev) = evidence.iter().find(|e| e.detail.contains('→')) {
                if let Some(part) = ev.detail.split('→').nth(1) {
                    let token = part.split('(').next().unwrap_or("").trim();
                    if config.classification_ids().iter().any(|id| id == token) {
                        classification = Some(token.to_string());
                        confidence = 0.55;
                    }
                }
            }
        }
        let evidence_json = serde_json::to_string(&evidence)?;
        let probe_json = serde_json::to_string(&meta.raw).ok();
        let prefix = crate::services::session_grouper::top_prefix(&file.relative);
        let db = state.db.lock();
        if db::source_file_already_ingested(&db, ingest_id, &file.relative)? {
            continue;
        }
        let session_id = db::structure::find_or_create_session(&db, show_id, &prefix, &start_date)?;
        let device_id = db::structure::upsert_device(&db, rec_type.as_deref(), rec_serial.as_deref())?;
        let sf = db::insert_source_file(
            &db,
            ingest_id,
            session_id,
            &file.path.to_string_lossy(),
            file.path.file_name().and_then(|s| s.to_str()).unwrap_or(""),
            &file.relative,
            file.size_bytes as i64,
            file.created.as_deref(),
            file.modified.as_deref(),
            meta.duration_ms,
            meta.codec.as_deref(),
            meta.width,
            meta.height,
            meta.fps.as_deref(),
            meta.audio_channels,
            meta.audio_codec.as_deref(),
            meta.timecode.as_deref(),
            rec_type.as_deref(),
            rec_serial.as_deref(),
            rec_channel.as_deref(),
            fp.as_deref(),
            probe_json.as_deref(),
        )?;
        let recording_id = db::insert_recording(
            &db,
            ingest_id,
            session_id,
            sf,
            classification.as_deref(),
            Some(confidence),
            &evidence_json,
            device_id,
            classification_origin,
        )?;
        db::structure::insert_segment(
            &db,
            recording_id,
            sf,
            &file.path.to_string_lossy(),
            &file.relative,
            meta.duration_ms,
            meta.timecode.as_deref(),
            fp.as_deref(),
            file.size_bytes as i64,
        )?;
    }
    let db = state.db.lock();
    let mut fps: Vec<String> = Vec::new();
    {
        let mut stmt = db.prepare("SELECT fingerprint FROM source_files WHERE ingest_id=?1 AND fingerprint IS NOT NULL")?;
        let rows = stmt.query_map(rusqlite::params![ingest_id], |r| r.get::<_, String>(0))?;
        for row in rows {
            fps.push(row?);
        }
    }
    if let Some(dup) = db::find_duplicate_by_fingerprints(&db, &fps, Some(ingest_id))? {
        db.execute(
            "UPDATE ingests SET duplicate_of_ingest_id=?1 WHERE id=?2 AND duplicate_of_ingest_id IS NULL",
            rusqlite::params![dup.previous_ingest_id, ingest_id],
        )?;
    }
    db::set_ingest_status(&db, ingest_id, "Needs Review", None)?;
    Ok(())
}

pub fn estimate_output_bytes(duration_ms: i64) -> i64 {
    // ~12 Mbps H.264 plus audio
    let seconds = (duration_ms as f64 / 1000.0).max(1.0);
    (seconds * 12_000_000.0 / 8.0) as i64
}

pub fn space_check(conn: &Connection, ingest_id: i64, config: &AppConfig, staging: &Path) -> anyhow::Result<crate::models::SpaceCheck> {
    let source_bytes = db::total_source_bytes(conn, ingest_id)? as u64;
    let duration = db::total_duration_ms(conn, ingest_id)?;
    let estimated = estimate_output_bytes(duration) as u64;
    let staging_free = crate::services::drive_monitor::disk_free_bytes(staging).unwrap_or(0);
    let nas_free = if config.nas_root.trim().is_empty() {
        None
    } else if crate::services::drive_monitor::nas_available(&config.nas_root) {
        crate::services::drive_monitor::disk_free_bytes(Path::new(&config.nas_root)).ok()
    } else {
        None
    };
    let need = estimated
        + estimated * config.space_headroom_percent as u64 / 100
        + config.space_safety_reserve_bytes;
    let staging_insufficient = staging_free < need;
    let nas_insufficient = nas_free.map(|f| f < need).unwrap_or(false);
    let nas_space_unknown = !config.nas_root.trim().is_empty() && nas_free.is_none();
    let warning = staging_insufficient || nas_insufficient || nas_space_unknown;
    let message = if staging_insufficient {
        format!(
            "Local staging may not have enough space. Need about {} (estimate + {}% headroom + {} reserve), {} free.",
            crate::human_bytes_pub(need),
            config.space_headroom_percent,
            crate::human_bytes_pub(config.space_safety_reserve_bytes),
            crate::human_bytes_pub(staging_free)
        )
    } else if nas_insufficient {
        "NAS may not have enough space for the estimated outputs.".into()
    } else if nas_space_unknown {
        "NAS space could not be measured. Confirm the volume is mounted before delivering.".into()
    } else {
        String::new()
    };
    Ok(crate::models::SpaceCheck {
        source_bytes,
        estimated_output_bytes: estimated,
        staging_free_bytes: staging_free,
        nas_free_bytes: nas_free,
        headroom_percent: config.space_headroom_percent,
        safety_reserve_bytes: config.space_safety_reserve_bytes,
        required_bytes: need,
        staging_insufficient,
        nas_insufficient,
        nas_space_unknown,
        warning,
        message,
    })
}
