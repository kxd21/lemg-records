use crate::config::AppConfig;
use crate::db;
use anyhow::Result;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

pub fn write_manifest(conn: &Connection, ingest_id: i64, config: &AppConfig) -> Result<std::path::PathBuf> {
    let (show_name, show_norm, show_date, staging) = db::ingest_context(conn, ingest_id)?;
    let staging = staging.unwrap_or_default();
    let item = db::ingest_item(conn, ingest_id)?;
    let recordings = db::load_recordings(conn, ingest_id)?;
    let volume = db::volume_name(conn, ingest_id)?;
    let files: Vec<Value> = recordings
        .iter()
        .map(|r| {
            let errors: Vec<String> = [
                r.transcode.error.clone(),
                r.verify.error.clone(),
                r.nas.error.clone(),
                r.dropbox.error.clone(),
            ]
            .into_iter()
            .flatten()
            .collect();
            json!({
                "recording_id": r.id,
                "original_filename": r.original_filename,
                "original_path": r.original_path,
                "recording_device": r.recorder_label,
                "recorder_type": r.recorder_type,
                "recorder_serial": r.recorder_serial,
                "recorder_channel": r.recorder_channel,
                "detected_type": r.classification,
                "classification_confidence": r.confidence,
                "technician_correction": r.classification_origin == "technician",
                "evidence": r.evidence,
                "output_filename": r.output_filename,
                "original_codec": r.codec,
                "original_resolution": format!("{}x{}", r.width.unwrap_or(0), r.height.unwrap_or(0)),
                "original_duration_ms": r.duration_ms,
                "checksum_sha256": r.sha256,
                "transcode_status": r.transcode.status,
                "verify_status": r.verify.status,
                "nas_status": r.nas.status,
                "dropbox_status": r.dropbox.status,
                "nas_path": r.nas.remote_path,
                "dropbox_path": r.dropbox.remote_path,
                "errors": errors,
            })
        })
        .collect();

    let body = json!({
        "show_name": show_name,
        "show_name_normalized": show_norm,
        "show_date": show_date,
        "ingest_id": ingest_id,
        "ingest_date": item.started_at,
        "ingest_status": item.status,
        "source_drive": volume,
        "transcode_complete": item.transcode_complete,
        "backup_verified": item.backup_verified,
        "safe_to_eject_source": item.safe_to_eject_source,
        "safe_to_erase_source": false,
        "encoding_preset": config.encoding.id,
        "recordings": files,
    });

    let dir = Path::new(&staging).join("Manifest");
    fs::create_dir_all(&dir)?;
    let path = dir.join("show.json");
    fs::write(&path, serde_json::to_string_pretty(&body)?)?;

    if !config.nas_root.trim().is_empty() && crate::services::drive_monitor::nas_available(&config.nas_root) {
        let year = crate::services::naming_engine::year_from_date(&show_date);
        let quarter = crate::services::naming_engine::quarter_from_date(&show_date);
        let dest_dir = crate::services::naming_engine::delivery_folder(
            &config.nas_folder_template,
            &config.nas_root,
            &year,
            &quarter,
            &show_name,
            "Manifest",
            "Manifest",
        );
        let dest = Path::new(&dest_dir);
        fs::create_dir_all(dest)?;
        fs::copy(&path, dest.join("show.json"))?;
    }
    Ok(path)
}
