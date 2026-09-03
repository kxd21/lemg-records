use crate::models::*;
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

pub mod structure;

pub fn open(path: &std::path::Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL;")?;
    conn.execute_batch(include_str!("schema.sql"))?;
    let _ = conn.execute("ALTER TABLE ingests ADD COLUMN selected_prefixes TEXT", []);
    let _ = conn.execute(
        "ALTER TABLE ingests ADD COLUMN hidden_from_recent INTEGER NOT NULL DEFAULT 0",
        [],
    );
    structure::migrate_show_model(&conn)?;
    refresh_unconfirmed_classification_hints(&conn)?;
    crate::services::adaptive_classifier::backfill_confirmed(&conn)?;
    Ok(conn)
}

fn refresh_unconfirmed_classification_hints(conn: &Connection) -> Result<()> {
    let rows: Vec<(i64, String, String, Option<String>)> = {
        let mut stmt = conn.prepare(
            "SELECT r.id, sf.relative_path, sf.original_filename, r.evidence_json
             FROM recordings r
             JOIN source_files sf ON sf.id=r.source_file_id
             WHERE r.needs_review=1 AND r.classification_origin='hint'",
        )?;
        let collected = stmt.query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
        collected
    };
    for (recording_id, relative_path, filename, evidence_json) in rows {
        let Some((classification, reason)) =
            crate::recorders::classify_from_name(&format!("{relative_path} {filename}"))
        else {
            continue;
        };
        let mut evidence: Vec<Evidence> = evidence_json
            .as_deref()
            .and_then(|json| serde_json::from_str(json).ok())
            .unwrap_or_default();
        evidence.retain(|item| {
            !matches!(
                item.kind.as_str(),
                "filename" | "channel" | "atem_input" | "atem_program" | "refreshed_hint"
            )
        });
        evidence.push(Evidence {
            kind: "refreshed_hint".into(),
            detail: format!("{reason} → {classification} (updated classifier; confirm before transcode)"),
        });
        conn.execute(
            "UPDATE recordings
             SET classification=?1, role=?1, confidence=0.65, evidence_json=?2
             WHERE id=?3 AND needs_review=1 AND classification_origin='hint'",
            params![classification, serde_json::to_string(&evidence)?, recording_id],
        )?;
    }
    Ok(())
}

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

pub fn recover_interrupted(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE pipeline_tasks
         SET status = 'Queued',
             error = 'Interrupted by application restart; will transcode this file again',
             percent = 0,
             updated_at = ?1
         WHERE stage = 'transcode' AND status IN ('Transcoding')",
        params![now()],
    )?;
    conn.execute(
        "UPDATE pipeline_tasks
         SET status = 'Queued',
             error = 'Interrupted during verify; will verify again',
             percent = 0,
             updated_at = ?1
         WHERE stage = 'verify' AND status IN ('Verifying')",
        params![now()],
    )?;
    conn.execute(
        "UPDATE pipeline_tasks
         SET status = 'Queued',
             error = NULL,
             updated_at = ?1
         WHERE stage = 'transcode' AND status = 'Failed'
           AND recording_id IN (SELECT recording_id FROM outputs WHERE verified_at IS NOT NULL)",
        params![now()],
    )?;
    conn.execute(
        "UPDATE pipeline_tasks
         SET status = CASE
           WHEN stage = 'nas' THEN 'Waiting for NAS'
           WHEN stage = 'dropbox' THEN 'Waiting for Dropbox'
           ELSE status
         END,
         updated_at = ?1
         WHERE status IN ('Copying to NAS', 'Uploading')",
        params![now()],
    )?;
    // Remountable source waits become Queued on restart so they retry when the SSD is back.
    conn.execute(
        "UPDATE pipeline_tasks
         SET status = 'Queued',
             updated_at = ?1
         WHERE status = 'Waiting for source'",
        params![now()],
    )?;
    conn.execute(
        "UPDATE ingests
         SET status = 'Queued', last_error = NULL, updated_at = ?1
         WHERE status = 'Waiting for source'",
        params![now()],
    )?;
    repair_unresolved_stems(conn)?;
    Ok(())
}

/// Fix output stems that still contain `{session}` / other template tokens.
fn repair_unresolved_stems(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.classification, r.sequence_index,
                sess.title, rooms.name, days.date, s.name_normalized, s.start_date
         FROM recordings r
         JOIN ingests i ON i.id = r.ingest_id
         LEFT JOIN sessions sess ON sess.id = r.session_id
         LEFT JOIN rooms ON rooms.id = sess.room_id
         LEFT JOIN show_days days ON days.id = sess.show_day_id
         LEFT JOIN shows s ON s.id = i.show_id
         WHERE r.output_stem LIKE '%{%'",
    )?;
    let rows: Vec<(
        i64,
        Option<String>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    if rows.is_empty() {
        return Ok(());
    }
    let config_path = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("Library/Application Support/com.lemg.records/config.json");
    let cfg = crate::config::AppConfig::load(&config_path);
    for (id, class, seq, title, room, day, show_norm, show_date) in rows {
        let Some(class) = class else { continue };
        let Some(show_norm) = show_norm else { continue };
        let show_date = show_date.unwrap_or_default();
        let session =
            crate::services::naming_engine::normalize_token(title.as_deref().unwrap_or("Session"));
        let room =
            crate::services::naming_engine::normalize_token(room.as_deref().unwrap_or("Room"));
        let day = day.unwrap_or_else(|| show_date.clone());
        let token = cfg.token_for_type(&class);
        let seq = seq.unwrap_or(1);
        let stem = crate::services::naming_engine::render_filename(
            &cfg, &show_norm, &show_date, &session, &room, &day, &token, seq,
        );
        if stem.contains('{') {
            log::warn!("could not repair output stem for recording {id}: {stem}");
            continue;
        }
        conn.execute(
            "UPDATE recordings SET output_stem=?1 WHERE id=?2",
            params![stem, id],
        )?;
        log::info!("repaired output stem for recording {id} → {stem}");
    }
    Ok(())
}

pub fn upsert_volume(
    conn: &Connection,
    uuid: &Option<String>,
    serial: &Option<String>,
    mount_name: &str,
    capacity: i64,
    protocol: &Option<String>,
    media_name: &Option<String>,
) -> Result<i64> {
    if let Some(u) = uuid {
        if let Some(id) = conn
            .query_row(
                "SELECT id FROM source_volumes WHERE volume_uuid = ?1",
                params![u],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        {
            conn.execute(
                "UPDATE source_volumes SET mount_name=?1, capacity_bytes=?2, protocol=?3, media_name=?4 WHERE id=?5",
                params![mount_name, capacity, protocol, media_name, id],
            )?;
            return Ok(id);
        }
    }
    conn.execute(
        "INSERT INTO source_volumes (volume_uuid, serial, mount_name, capacity_bytes, protocol, media_name, first_seen_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7)",
        params![uuid, serial, mount_name, capacity, protocol, media_name, now()],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn find_duplicate_for_volume(conn: &Connection, volume_id: i64) -> Result<Option<DuplicateWarning>> {
    let row = conn
        .query_row(
            "SELECT i.id, s.name, s.show_date, i.started_at, i.status,
                    (SELECT status FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage = 'nas' ORDER BY t.id DESC LIMIT 1),
                    (SELECT status FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage = 'dropbox' ORDER BY t.id DESC LIMIT 1)
             FROM ingests i
             LEFT JOIN shows s ON s.id = i.show_id
             WHERE i.source_volume_id = ?1
             ORDER BY i.id DESC
             LIMIT 1",
            params![volume_id],
            |r| {
                Ok(DuplicateWarning {
                    previous_ingest_id: r.get(0)?,
                    previous_show_name: r.get::<_, Option<String>>(1)?.unwrap_or_else(|| "Unknown show".into()),
                    previous_show_date: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    previous_ingest_date: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    ingest_status: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    nas_status: r.get::<_, Option<String>>(5)?.unwrap_or_else(|| "Unknown".into()),
                    dropbox_status: r.get::<_, Option<String>>(6)?.unwrap_or_else(|| "Unknown".into()),
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn find_duplicate_by_fingerprints(
    conn: &Connection,
    fingerprints: &[String],
    exclude_ingest_id: Option<i64>,
) -> Result<Option<DuplicateWarning>> {
    if fingerprints.is_empty() {
        return Ok(None);
    }
    let mut matched = 0i64;
    let mut ingest_id: Option<i64> = None;
    for fp in fingerprints {
        let id = if let Some(ex) = exclude_ingest_id {
            conn.query_row(
                "SELECT ingest_id FROM source_files WHERE fingerprint = ?1 AND ingest_id != ?2 ORDER BY id DESC LIMIT 1",
                params![fp, ex],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        } else {
            conn.query_row(
                "SELECT ingest_id FROM source_files WHERE fingerprint = ?1 ORDER BY id DESC LIMIT 1",
                params![fp],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        };
        if let Some(id) = id {
            matched += 1;
            ingest_id = Some(id);
        }
    }
    if matched < 2 {
        return Ok(None);
    }
    if let Some(id) = ingest_id {
        return find_duplicate_for_ingest(conn, id);
    }
    Ok(None)
}

pub fn find_duplicate_for_ingest(conn: &Connection, ingest_id: i64) -> Result<Option<DuplicateWarning>> {
    let row = conn
        .query_row(
            "SELECT i.id, s.name, s.show_date, i.started_at, i.status,
                    (SELECT status FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage = 'nas' ORDER BY t.id DESC LIMIT 1),
                    (SELECT status FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage = 'dropbox' ORDER BY t.id DESC LIMIT 1)
             FROM ingests i
             LEFT JOIN shows s ON s.id = i.show_id
             WHERE i.id = ?1",
            params![ingest_id],
            |r| {
                Ok(DuplicateWarning {
                    previous_ingest_id: r.get(0)?,
                    previous_show_name: r.get::<_, Option<String>>(1)?.unwrap_or_else(|| "Unknown show".into()),
                    previous_show_date: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    previous_ingest_date: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    ingest_status: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    nas_status: r.get::<_, Option<String>>(5)?.unwrap_or_else(|| "Unknown".into()),
                    dropbox_status: r.get::<_, Option<String>>(6)?.unwrap_or_else(|| "Unknown".into()),
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn create_show(
    conn: &Connection,
    name: &str,
    name_normalized: &str,
    start_date: &str,
    end_date: &str,
    client: &Option<String>,
    venue: &Option<String>,
    location: &Option<String>,
    technician: &Option<String>,
    notes: &Option<String>,
) -> Result<i64> {
    structure::create_show(
        conn,
        name,
        name_normalized,
        start_date,
        end_date,
        client,
        venue,
        location,
        technician,
        notes,
    )
}

pub fn create_ingest(
    conn: &Connection,
    show_id: i64,
    volume_id: i64,
    mount_path: &str,
    staging_path: &str,
    duplicate_of: Option<i64>,
    duplicate_ack: bool,
    selected_prefixes: &str,
    source_volume_uuid: Option<&str>,
) -> Result<i64> {
    let ts = now();
    conn.execute(
        "INSERT INTO ingests (show_id, source_volume_id, source_mount_path, status, staging_path, started_at, duplicate_of_ingest_id, duplicate_acknowledged, selected_prefixes, source_volume_uuid, created_at, updated_at)
         VALUES (?1,?2,?3,'ShowInfoEntered',?4,?5,?6,?7,?8,?9,?5,?5)",
        params![show_id, volume_id, mount_path, staging_path, ts, duplicate_of, duplicate_ack as i64, selected_prefixes, source_volume_uuid],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn set_ingest_status(conn: &Connection, ingest_id: i64, status: &str, error: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE ingests SET status=?1, last_error=?2, updated_at=?3, completed_at=CASE WHEN ?1='Delivered' THEN ?3 ELSE completed_at END WHERE id=?4",
        params![status, error, now(), ingest_id],
    )?;
    Ok(())
}

pub fn create_session(conn: &Connection, ingest_id: i64, label: &str) -> Result<i64> {
    conn.execute(
        "INSERT INTO recording_sessions (ingest_id, label, technician_confirmed) VALUES (?1,?2,0)",
        params![ingest_id, label],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn ingest_selected_prefixes(conn: &Connection, ingest_id: i64) -> Result<Vec<String>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT selected_prefixes FROM ingests WHERE id=?1",
            params![ingest_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    Ok(raw
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn previous_show_for_prefix(conn: &Connection, prefix: &str) -> Result<Option<String>> {
    let like = if prefix.is_empty() {
        "%".to_string()
    } else {
        format!("{prefix}/%")
    };
    Ok(conn
        .query_row(
            "SELECT s.name
             FROM source_files sf
             JOIN ingests i ON i.id = sf.ingest_id
             JOIN shows s ON s.id = i.show_id
             WHERE (
               (?1 != '' AND (sf.relative_path = ?1 OR sf.relative_path LIKE ?2))
               OR (?1 = '' AND instr(replace(sf.relative_path, '\\', '/'), '/') = 0)
             )
             ORDER BY sf.id DESC
             LIMIT 1",
            params![prefix, like],
            |r| r.get(0),
        )
        .optional()?)
}

#[allow(clippy::too_many_arguments)]
pub fn source_file_already_ingested(conn: &Connection, ingest_id: i64, relative_path: &str) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM source_files WHERE ingest_id=?1 AND relative_path=?2",
        params![ingest_id, relative_path],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn insert_source_file(
    conn: &Connection,
    ingest_id: i64,
    session_id: i64,
    original_path: &str,
    original_filename: &str,
    relative_path: &str,
    size_bytes: i64,
    file_created_at: Option<&str>,
    file_modified_at: Option<&str>,
    duration_ms: Option<i64>,
    codec: Option<&str>,
    width: Option<i64>,
    height: Option<i64>,
    fps: Option<&str>,
    audio_channels: Option<i64>,
    audio_codec: Option<&str>,
    timecode: Option<&str>,
    recorder_type: Option<&str>,
    recorder_serial: Option<&str>,
    recorder_channel: Option<&str>,
    fingerprint: Option<&str>,
    probe_json: Option<&str>,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO source_files (
            ingest_id, session_id, original_path, original_filename, relative_path, size_bytes,
            file_created_at, file_modified_at, duration_ms, codec, width, height, fps,
            audio_channels, audio_codec, timecode, recorder_type, recorder_serial, recorder_channel,
            fingerprint, probe_json
         ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)",
        params![
            ingest_id, session_id, original_path, original_filename, relative_path, size_bytes,
            file_created_at, file_modified_at, duration_ms, codec, width, height, fps,
            audio_channels, audio_codec, timecode, recorder_type, recorder_serial, recorder_channel,
            fingerprint, probe_json
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn insert_recording(
    conn: &Connection,
    ingest_id: i64,
    session_id: i64,
    source_file_id: i64,
    classification: Option<&str>,
    confidence: Option<f64>,
    evidence_json: &str,
    device_id: Option<i64>,
    classification_origin: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO recordings (ingest_id, session_id, source_file_id, classification, role, confidence, needs_review, classification_origin, evidence_json, device_id)
         VALUES (?1,?2,?3,?4,?4,?5,1,?6,?7,?8)",
        params![ingest_id, session_id, source_file_id, classification, confidence, classification_origin, evidence_json, device_id],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn lookup_device_profile(
    conn: &Connection,
    recorder_type: &str,
    serial: Option<&str>,
    channel: Option<&str>,
) -> Result<Option<String>> {
    if serial.is_some() || channel.is_some() {
        if let Some(mapped) = conn
            .query_row(
                "SELECT mapped_classification FROM device_profiles
                 WHERE recorder_type=?1
                   AND COALESCE(serial, '')=COALESCE(?2, '')
                   AND COALESCE(channel, '')=COALESCE(?3, '')
                   AND remembered=1
                 ORDER BY id DESC LIMIT 1",
                params![recorder_type, serial, channel],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(Some(mapped));
        }
    }
    if let (Some(s), Some(c)) = (serial, channel) {
        if let Some(mapped) = conn
            .query_row(
                "SELECT mapped_classification FROM device_profiles
                 WHERE recorder_type=?1 AND serial=?2 AND channel=?3 AND remembered=1",
                params![recorder_type, s, c],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(Some(mapped));
        }
    }
    if let Some(s) = serial {
        if let Some(mapped) = conn
            .query_row(
                "SELECT mapped_classification FROM device_profiles
                 WHERE recorder_type=?1 AND serial=?2 AND (channel IS NULL OR channel='') AND remembered=1
                 ORDER BY id DESC LIMIT 1",
                params![recorder_type, s],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            return Ok(Some(mapped));
        }
    }
    Ok(None)
}

pub fn remember_profile(
    conn: &Connection,
    recorder_type: &str,
    serial: Option<&str>,
    channel: Option<&str>,
    mapped: &str,
    confirmed_by: Option<&str>,
) -> Result<()> {
    // SQLite UNIQUE indexes treat NULL values as distinct, so replace the
    // logical identity explicitly before saving the latest technician choice.
    conn.execute(
        "DELETE FROM device_profiles
         WHERE recorder_type=?1
           AND COALESCE(serial, '')=COALESCE(?2, '')
           AND COALESCE(channel, '')=COALESCE(?3, '')",
        params![recorder_type, serial, channel],
    )?;
    conn.execute(
        "INSERT INTO device_profiles (recorder_type, serial, channel, mapped_classification, remembered, confirmed_by, confirmed_at)
         VALUES (?1,?2,?3,?4,1,?5,?6)",
        params![recorder_type, serial, channel, mapped, confirmed_by, now()],
    )?;
    Ok(())
}

pub fn update_classification(
    conn: &Connection,
    recording_id: i64,
    classification: &str,
    origin: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE recordings SET classification=?1, role=?1, classification_origin=?2, needs_review=0, technician_corrected=1, confidence=1.0 WHERE id=?3",
        params![classification, origin, recording_id],
    )?;
    Ok(())
}

pub fn set_output_stem(conn: &Connection, recording_id: i64, seq: i64, stem: &str) -> Result<()> {
    conn.execute(
        "UPDATE recordings SET sequence_index=?1, output_stem=?2 WHERE id=?3",
        params![seq, stem, recording_id],
    )?;
    Ok(())
}

pub fn create_pipeline_tasks(conn: &Connection, ingest_id: i64, recording_id: i64) -> Result<()> {
    let ts = now();
    for stage in ["transcode", "verify", "nas", "dropbox"] {
        conn.execute(
            "INSERT OR IGNORE INTO pipeline_tasks (recording_id, ingest_id, stage, status, attempt_count, updated_at)
             VALUES (?1,?2,?3,'Queued',0,?4)",
            params![recording_id, ingest_id, stage, ts],
        )?;
    }
    Ok(())
}

pub fn update_task(
    conn: &Connection,
    task_id: i64,
    status: &str,
    percent: f64,
    rate_bps: Option<f64>,
    eta: Option<i64>,
    error: Option<&str>,
    checkpoint: Option<&str>,
    progress_bytes: Option<i64>,
    total_bytes: Option<i64>,
) -> Result<()> {
    conn.execute(
        "UPDATE pipeline_tasks SET status=?1, percent=?2, rate_bps=?3, eta_seconds=?4, error=?5, checkpoint_json=?6,
         progress_bytes=COALESCE(?7, progress_bytes), total_bytes=COALESCE(?8, total_bytes), updated_at=?9
         WHERE id=?10",
        params![status, percent, rate_bps, eta, error, checkpoint, progress_bytes, total_bytes, now(), task_id],
    )?;
    Ok(())
}

pub fn bump_attempt(conn: &Connection, task_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE pipeline_tasks SET attempt_count = attempt_count + 1, started_at=?1, updated_at=?1 WHERE id=?2",
        params![now(), task_id],
    )?;
    Ok(())
}

pub fn upsert_output(
    conn: &Connection,
    recording_id: i64,
    staging_path: &str,
    filename: &str,
    sha256: Option<&str>,
    codec: Option<&str>,
    width: Option<i64>,
    height: Option<i64>,
    duration_ms: Option<i64>,
    size_bytes: Option<i64>,
    has_audio: Option<bool>,
    verified_at: Option<&str>,
) -> Result<()> {
    conn.execute(
        "INSERT INTO outputs (recording_id, staging_path, filename, sha256, output_hash, codec, width, height, duration_ms, size_bytes, has_audio, verified_at, verification_status)
         VALUES (?1,?2,?3,?4,?4,?5,?6,?7,?8,?9,?10,?11, CASE WHEN ?11 IS NOT NULL THEN 'verified' ELSE 'transcoded' END)
         ON CONFLICT(recording_id) DO UPDATE SET
           staging_path=excluded.staging_path,
           filename=excluded.filename,
           sha256=COALESCE(excluded.sha256, outputs.sha256),
           output_hash=COALESCE(excluded.output_hash, outputs.output_hash),
           codec=COALESCE(excluded.codec, outputs.codec),
           width=COALESCE(excluded.width, outputs.width),
           height=COALESCE(excluded.height, outputs.height),
           duration_ms=COALESCE(excluded.duration_ms, outputs.duration_ms),
           size_bytes=COALESCE(excluded.size_bytes, outputs.size_bytes),
           has_audio=COALESCE(excluded.has_audio, outputs.has_audio),
           verified_at=COALESCE(excluded.verified_at, outputs.verified_at),
           verification_status=COALESCE(excluded.verification_status, outputs.verification_status)",
        params![
            recording_id, staging_path, filename, sha256, codec, width, height, duration_ms, size_bytes,
            has_audio.map(|b| b as i64), verified_at
        ],
    )?;
    Ok(())
}

pub fn insert_receipt(
    conn: &Connection,
    recording_id: i64,
    destination: &str,
    remote_path: &str,
    bytes: i64,
    checksum_match: bool,
) -> Result<()> {
    conn.execute(
        "INSERT INTO delivery_receipts (recording_id, destination, remote_path, bytes, checksum_match, completed_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        params![recording_id, destination, remote_path, bytes, checksum_match as i64, now()],
    )?;
    if let Ok(output_id) = conn.query_row(
        "SELECT id FROM outputs WHERE recording_id=?1",
        params![recording_id],
        |r| r.get::<_, i64>(0),
    ) {
        conn.execute(
            "INSERT INTO deliveries (output_id, destination, status, remote_path, bytes, checksum_match, completed_at)
             VALUES (?1,?2, CASE WHEN ?3=1 THEN 'Delivered' ELSE 'Failed' END, ?4,?5,?3,?6)",
            params![output_id, destination, checksum_match as i64, remote_path, bytes, now()],
        )?;
    }
    Ok(())
}

pub fn list_ingest_items(conn: &Connection, where_sql: &str, limit: i64) -> Result<Vec<IngestListItem>> {
    let sql = format!(
        "SELECT i.id, i.status, s.name, COALESCE(NULLIF(s.start_date,''), s.show_date), i.started_at, i.last_error,
                (SELECT COUNT(*) FROM recordings r WHERE r.ingest_id = i.id),
                (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage='nas' AND t.status='Delivered'),
                (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id = i.id AND t.stage IN ('transcode','verify','nas') AND t.status='Failed'),
                (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='verify') > 0
                 AND NOT EXISTS (SELECT 1 FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='verify' AND t.status != 'Delivered'),
                (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='nas') > 0
                 AND NOT EXISTS (SELECT 1 FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='nas' AND t.status != 'Delivered'),
                (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='dropbox') > 0
                 AND NOT EXISTS (SELECT 1 FROM pipeline_tasks t WHERE t.ingest_id=i.id AND t.stage='dropbox' AND t.status != 'Delivered')
         FROM ingests i
         LEFT JOIN shows s ON s.id = i.show_id
         {where_sql}
         ORDER BY i.id DESC
         LIMIT ?1"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![limit], |r| {
        let transcode_complete: bool = r.get::<_, i64>(9)? != 0;
        let nas_complete: bool = r.get::<_, i64>(10)? != 0;
        let dropbox_complete: bool = r.get::<_, i64>(11)? != 0;
        Ok(IngestListItem {
            id: r.get(0)?,
            status: r.get(1)?,
            show_name: r.get(2)?,
            show_date: r.get(3)?,
            started_at: r.get(4)?,
            last_error: r.get(5)?,
            recording_count: r.get(6)?,
            delivered_count: r.get(7)?,
            failed_count: r.get(8)?,
            transcode_complete,
            nas_complete,
            dropbox_complete,
            backup_verified: nas_complete && dropbox_complete,
            // Never claim the source SSD is safe to erase.
            safe_to_eject_source: false,
        })
    })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub fn ingest_item(conn: &Connection, ingest_id: i64) -> Result<IngestListItem> {
    let mut items = list_ingest_items(conn, &format!("WHERE i.id = {ingest_id}"), 1)?;
    items.pop().ok_or_else(|| anyhow::anyhow!("ingest not found"))
}

pub fn load_show(conn: &Connection, show_id: i64) -> Result<ShowInfo> {
    Ok(conn.query_row(
        "SELECT id, name, name_normalized, COALESCE(NULLIF(start_date,''), show_date), client, venue, location, technician, notes,
                COALESCE(NULLIF(start_date,''), show_date), COALESCE(NULLIF(end_date,''), show_date) FROM shows WHERE id=?1",
        params![show_id],
        |r| {
            Ok(ShowInfo {
                id: r.get(0)?,
                name: r.get(1)?,
                name_normalized: r.get(2)?,
                show_date: r.get(3)?,
                client: r.get(4)?,
                venue: r.get(5)?,
                location: r.get(6)?,
                technician: r.get(7)?,
                notes: r.get(8)?,
                start_date: r.get(9)?,
                end_date: r.get(10)?,
            })
        },
    )?)
}

pub fn ingest_show_id(conn: &Connection, ingest_id: i64) -> Result<Option<i64>> {
    Ok(conn.query_row("SELECT show_id FROM ingests WHERE id=?1", params![ingest_id], |r| r.get(0))?)
}

pub fn ingest_row(
    conn: &Connection,
    ingest_id: i64,
) -> Result<(String, Option<String>, Option<String>, Option<i64>, i64, i64)> {
    Ok(conn.query_row(
        "SELECT status, source_mount_path, staging_path, duplicate_of_ingest_id, space_warning, space_acknowledged FROM ingests WHERE id=?1",
        params![ingest_id],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?)
}

pub fn ingest_volume_uuid(conn: &Connection, ingest_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(NULLIF(i.source_volume_uuid,''), v.volume_uuid)
             FROM ingests i
             LEFT JOIN source_volumes v ON v.id = i.source_volume_id
             WHERE i.id=?1",
            params![ingest_id],
            |r| r.get(0),
        )
        .optional()?
        .flatten())
}

/// When an SSD remounts at a new path, rewrite ingest + source_file paths by volume UUID.
pub fn remount_ingest_paths(conn: &Connection, ingest_id: i64, new_mount: &str) -> Result<()> {
    let old = conn
        .query_row(
            "SELECT source_mount_path FROM ingests WHERE id=?1",
            params![ingest_id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    conn.execute(
        "UPDATE ingests SET source_mount_path=?1, updated_at=?2 WHERE id=?3",
        params![new_mount, now(), ingest_id],
    )?;
    if let Some(old) = old.filter(|p| !p.is_empty() && p != new_mount) {
        // Rewrite absolute source paths that still point at the old mount.
        let mut stmt = conn.prepare(
            "SELECT id, original_path FROM source_files WHERE ingest_id=?1 AND original_path LIKE ?2",
        )?;
        let rows: Vec<(i64, String)> = stmt
            .query_map(params![ingest_id, format!("{old}%")], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        for (id, path) in rows {
            let rewritten = path.replacen(&old, new_mount, 1);
            conn.execute(
                "UPDATE source_files SET original_path=?1 WHERE id=?2",
                params![rewritten, id],
            )?;
        }
    }
    Ok(())
}

pub fn set_space(
    conn: &Connection,
    ingest_id: i64,
    estimated: i64,
    staging_free: i64,
    nas_free: Option<i64>,
    warning: bool,
) -> Result<()> {
    conn.execute(
        "UPDATE ingests SET estimated_output_bytes=?1, staging_free_bytes=?2, nas_free_bytes=?3, space_warning=?4, updated_at=?5 WHERE id=?6",
        params![estimated, staging_free, nas_free, warning as i64, now(), ingest_id],
    )?;
    Ok(())
}

pub fn ack_space(conn: &Connection, ingest_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE ingests SET space_acknowledged=1, updated_at=?1 WHERE id=?2",
        params![now(), ingest_id],
    )?;
    Ok(())
}

pub fn recording_ids(conn: &Connection, ingest_id: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare("SELECT id FROM recordings WHERE ingest_id=?1 ORDER BY id")?;
    let rows = stmt.query_map(params![ingest_id], |r| r.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn next_task(
    conn: &Connection,
    ingest_id: i64,
    stage: &str,
    ready_statuses: &[&str],
) -> Result<Option<(i64, i64)>> {
    let row = match ready_statuses {
        ["Queued"] => conn
            .query_row(
                "SELECT id, recording_id FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2 AND status='Queued' ORDER BY id LIMIT 1",
                params![ingest_id, stage],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        ["Queued", "Failed"] => conn
            .query_row(
                "SELECT id, recording_id FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2 AND status IN ('Queued','Failed') ORDER BY id LIMIT 1",
                params![ingest_id, stage],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        ["Queued", "Waiting for source"] => conn
            .query_row(
                "SELECT id, recording_id FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2 AND status IN ('Queued','Waiting for source') ORDER BY id LIMIT 1",
                params![ingest_id, stage],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        _ => conn
            .query_row(
                "SELECT id, recording_id FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2 AND status IN ('Queued','Failed','Waiting for NAS','Waiting for Dropbox','Waiting for source') ORDER BY id LIMIT 1",
                params![ingest_id, stage],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
    };
    Ok(row)
}

pub fn task_status(conn: &Connection, recording_id: i64, stage: &str) -> Result<String> {
    Ok(conn.query_row(
        "SELECT status FROM pipeline_tasks WHERE recording_id=?1 AND stage=?2",
        params![recording_id, stage],
        |r| r.get(0),
    )?)
}

pub fn task_id(conn: &Connection, recording_id: i64, stage: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT id FROM pipeline_tasks WHERE recording_id=?1 AND stage=?2",
        params![recording_id, stage],
        |r| r.get(0),
    )?)
}

/// Hide successful ingests from the Recent list without deleting operational history.
/// Failed ingests are intentionally retained so they can still be inspected or retried.
pub fn clear_recent_ingests(conn: &Connection) -> Result<u64> {
    let changed = conn.execute(
        "UPDATE ingests
         SET hidden_from_recent = 1
         WHERE status = 'Delivered' AND hidden_from_recent = 0",
        [],
    )?;
    Ok(changed as u64)
}

pub fn active_ingest_ids(conn: &Connection) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM ingests WHERE status NOT IN ('Delivered') ORDER BY id",
    )?;
    let rows = stmt.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn retry_task(conn: &Connection, task_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE pipeline_tasks SET status='Queued', error=NULL, percent=0, updated_at=?1 WHERE id=?2",
        params![now(), task_id],
    )?;
    Ok(())
}

pub fn load_recordings(conn: &Connection, ingest_id: i64) -> Result<Vec<RecordingDetail>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.source_file_id, sf.original_filename, sf.original_path, sf.relative_path,
                sf.duration_ms, sf.codec, sf.width, sf.height, sf.fps, sf.size_bytes,
                sf.audio_channels, sf.audio_codec, sf.probe_json,
                sf.file_created_at, sf.file_modified_at, sf.timecode,
                sf.recorder_type, sf.recorder_serial, sf.recorder_channel,
                r.classification, r.confidence, r.needs_review, r.classification_origin, r.evidence_json,
                r.sequence_index, r.output_stem, o.filename, o.sha256,
                r.session_id, sess.title, rooms.name, days.date
         FROM recordings r
         JOIN source_files sf ON sf.id = r.source_file_id
         LEFT JOIN outputs o ON o.recording_id = r.id
         LEFT JOIN sessions sess ON sess.id = r.session_id
         LEFT JOIN rooms ON rooms.id = sess.room_id
         LEFT JOIN show_days days ON days.id = sess.show_day_id
         WHERE r.ingest_id = ?1
         ORDER BY days.day_number, rooms.name, sess.title, r.id",
    )?;
    let rows = stmt.query_map(params![ingest_id], |row| {
        let probe_json: Option<String> = row.get(13)?;
        let parsed_metadata = probe_json
            .as_deref()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
            .map(crate::services::metadata_extractor::parse_probe);
        let is_interlaced = parsed_metadata
            .as_ref()
            .and_then(|metadata| metadata.field_order.as_deref())
            .map(crate::pipeline::verification_engine::is_interlaced_order)
            .unwrap_or(false);
        let embedded_recorded_at = parsed_metadata.and_then(|metadata| metadata.recorded_at);
        let file_created_at: Option<String> = row.get(14)?;
        let file_modified_at: Option<String> = row.get(15)?;
        let source_timecode: Option<String> = row.get(16)?;
        let (recorded_at, recorded_at_source) = if let Some(value) = embedded_recorded_at {
            (Some(value), Some("Embedded camera metadata".to_string()))
        } else if let Some(value) = file_created_at {
            (Some(value), Some("File creation time".to_string()))
        } else if let Some(value) = file_modified_at {
            (Some(value), Some("File modified time".to_string()))
        } else {
            (None, None)
        };
        let evidence_json: Option<String> = row.get(24)?;
        let evidence: Vec<Evidence> = evidence_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_default();
        Ok(RecordingDetail {
                id: row.get(0)?,
                source_file_id: row.get(1)?,
                original_filename: row.get(2)?,
                original_path: row.get(3)?,
                relative_path: row.get(4)?,
                duration_ms: row.get(5)?,
                codec: row.get(6)?,
                width: row.get(7)?,
                height: row.get(8)?,
                fps: row.get(9)?,
                size_bytes: row.get(10)?,
                audio_channels: row.get(11)?,
                audio_codec: row.get(12)?,
                is_interlaced,
                recorded_at,
                recorded_at_source,
                source_timecode,
                recorder_type: row.get(17)?,
                recorder_label: None,
                recorder_serial: row.get(18)?,
                recorder_channel: row.get(19)?,
                classification: row.get(20)?,
                confidence: row.get(21)?,
                needs_review: row.get::<_, i64>(22)? != 0,
                classification_origin: row.get(23)?,
                evidence,
                sequence_index: row.get(25)?,
                output_stem: row.get(26)?,
                output_filename: row.get(27)?,
                sha256: row.get(28)?,
                session_id: row.get(29)?,
                session_title: row.get(30)?,
                room_name: row.get(31)?,
                day_date: row.get(32)?,
                overall_status: String::new(),
                transcode: TaskView {
                    id: None,
                    stage: "transcode".into(),
                    status: "Queued".into(),
                    percent: 0.0,
                    rate_bps: None,
                    eta_seconds: None,
                    error: None,
                    remote_path: None,
                },
                verify: TaskView {
                    id: None,
                    stage: "verify".into(),
                    status: "Queued".into(),
                    percent: 0.0,
                    rate_bps: None,
                    eta_seconds: None,
                    error: None,
                    remote_path: None,
                },
                nas: TaskView {
                    id: None,
                    stage: "nas".into(),
                    status: "Queued".into(),
                    percent: 0.0,
                    rate_bps: None,
                    eta_seconds: None,
                    error: None,
                    remote_path: None,
                },
                dropbox: TaskView {
                    id: None,
                    stage: "dropbox".into(),
                    status: "Queued".into(),
                    percent: 0.0,
                    rate_bps: None,
                    eta_seconds: None,
                    error: None,
                    remote_path: None,
                },
            })
    })?;
    let mut recordings = Vec::new();
    for row in rows {
        recordings.push(row?);
    }
    for rec in &mut recordings {
        rec.recorder_label = recorder_label(rec);
        fill_tasks(conn, rec)?;
        rec.overall_status = derive_overall(rec);
    }
    Ok(recordings)
}

fn recorder_label(rec: &RecordingDetail) -> Option<String> {
    let kind = rec.recorder_type.as_deref()?;
    let mut label = match kind {
        "aja_ki_pro_go" => "Ki Pro GO".to_string(),
        "atem_iso" => "ATEM ISO".to_string(),
        "hyperdeck" => "HyperDeck".to_string(),
        other => other.to_string(),
    };
    if let Some(ch) = &rec.recorder_channel {
        label.push_str(" Channel ");
        label.push_str(ch);
    }
    Some(label)
}

fn fill_tasks(conn: &Connection, rec: &mut RecordingDetail) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, stage, status, percent, rate_bps, eta_seconds, error FROM pipeline_tasks WHERE recording_id=?1",
    )?;
    let rows = stmt.query_map(params![rec.id], |r| {
        Ok(TaskView {
            id: Some(r.get(0)?),
            stage: r.get(1)?,
            status: r.get(2)?,
            percent: r.get::<_, Option<f64>>(3)?.unwrap_or(0.0),
            rate_bps: r.get(4)?,
            eta_seconds: r.get(5)?,
            error: r.get(6)?,
            remote_path: None,
        })
    })?;
    for row in rows {
        let t = row?;
        match t.stage.as_str() {
            "transcode" => rec.transcode = t,
            "verify" => rec.verify = t,
            "nas" => rec.nas = t,
            "dropbox" => rec.dropbox = t,
            _ => {}
        }
    }
    if let Ok(path) = conn.query_row(
        "SELECT remote_path FROM delivery_receipts WHERE recording_id=?1 AND destination='nas' ORDER BY id DESC LIMIT 1",
        params![rec.id],
        |r| r.get::<_, Option<String>>(0),
    ) {
        rec.nas.remote_path = path;
    }
    if let Ok(path) = conn.query_row(
        "SELECT remote_path FROM delivery_receipts WHERE recording_id=?1 AND destination='dropbox' ORDER BY id DESC LIMIT 1",
        params![rec.id],
        |r| r.get::<_, Option<String>>(0),
    ) {
        rec.dropbox.remote_path = path;
    }
    Ok(())
}

fn derive_overall(rec: &RecordingDetail) -> String {
    if rec.nas.status == "Failed" || rec.transcode.status == "Failed" || rec.verify.status == "Failed" {
        return "Failed".into();
    }
    if rec.nas.status == "Delivered" && rec.dropbox.status == "Delivered" {
        return "Delivered".into();
    }
    if rec.dropbox.status == "Uploading" {
        return "Uploading".into();
    }
    if rec.dropbox.status == "Waiting for Dropbox" {
        if rec.nas.status == "Delivered" {
            return "NAS delivered · Dropbox waiting".into();
        }
        return "Waiting for Dropbox".into();
    }
    if rec.nas.status == "Copying to NAS" {
        return "Copying to NAS".into();
    }
    if rec.nas.status == "Waiting for NAS" {
        return "Waiting for NAS".into();
    }
    if rec.verify.status == "Verifying" {
        return "Verifying".into();
    }
    if rec.transcode.status == "Transcoding" {
        return "Transcoding".into();
    }
    if rec.needs_review || rec.classification.is_none() {
        return "Needs Review".into();
    }
    if rec.transcode.status == "Queued" {
        return "Queued".into();
    }
    rec.transcode.status.clone()
}

pub fn source_file_path(conn: &Connection, source_file_id: i64) -> Result<(String, Option<i64>)> {
    Ok(conn.query_row(
        "SELECT original_path, duration_ms FROM source_files WHERE id=?1",
        params![source_file_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub fn recording_source(conn: &Connection, recording_id: i64) -> Result<(String, Option<i64>, Option<i64>, Option<String>, i64, Option<String>, Option<String>)> {
    Ok(conn.query_row(
        "SELECT sf.original_path, sf.duration_ms, sf.audio_channels, r.output_stem, r.ingest_id, r.classification, sf.codec
         FROM recordings r JOIN source_files sf ON sf.id = r.source_file_id WHERE r.id=?1",
        params![recording_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
    )?)
}

pub fn recording_probe_json(conn: &Connection, recording_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT sf.probe_json FROM recordings r JOIN source_files sf ON sf.id = r.source_file_id WHERE r.id=?1",
            params![recording_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn recording_is_interlaced(conn: &Connection, recording_id: i64) -> bool {
    let Ok(Some(json)) = recording_probe_json(conn, recording_id) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) else {
        return false;
    };
    let order = v
        .get("streams")
        .and_then(|s| s.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|s| s.get("codec_type").and_then(|x| x.as_str()) == Some("video"))
        })
        .and_then(|s| s.get("field_order"))
        .and_then(|x| x.as_str())
        .unwrap_or("progressive");
    crate::pipeline::verification_engine::is_interlaced_order(order)
}

pub fn recording_session_title(conn: &Connection, recording_id: i64) -> Result<String> {
    Ok(conn
        .query_row(
            "SELECT COALESCE(NULLIF(sess.title,''), 'Session')
             FROM recordings r
             LEFT JOIN sessions sess ON sess.id = r.session_id
             WHERE r.id=?1",
            params![recording_id],
            |r| r.get(0),
        )
        .unwrap_or_else(|_| "Session".into()))
}

pub fn output_for(conn: &Connection, recording_id: i64) -> Result<Option<(String, String, Option<String>, Option<i64>)>> {
    Ok(conn
        .query_row(
            "SELECT staging_path, filename, sha256, duration_ms FROM outputs WHERE recording_id=?1",
            params![recording_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?)
}

pub fn ingest_context(conn: &Connection, ingest_id: i64) -> Result<(String, String, String, Option<String>)> {
    Ok(conn.query_row(
        "SELECT s.name, s.name_normalized, COALESCE(NULLIF(s.start_date,''), s.show_date), i.staging_path
         FROM ingests i JOIN shows s ON s.id = i.show_id WHERE i.id=?1",
        params![ingest_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?)
}

pub fn checkpoint(conn: &Connection, task_id: i64) -> Result<Option<String>> {
    Ok(conn.query_row(
        "SELECT checkpoint_json FROM pipeline_tasks WHERE id=?1",
        params![task_id],
        |r| r.get(0),
    )?)
}

pub fn all_verified(conn: &Connection, ingest_id: i64) -> Result<bool> {
    stage_complete(conn, ingest_id, "verify")
}

fn stage_complete(conn: &Connection, ingest_id: i64, stage: &str) -> Result<bool> {
    let total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2",
        params![ingest_id, stage],
        |r| r.get(0),
    )?;
    if total == 0 {
        return Ok(false);
    }
    let pending: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pipeline_tasks WHERE ingest_id=?1 AND stage=?2 AND status != 'Delivered'",
        params![ingest_id, stage],
        |r| r.get(0),
    )?;
    Ok(pending == 0)
}

pub fn all_nas_delivered(conn: &Connection, ingest_id: i64) -> Result<bool> {
    stage_complete(conn, ingest_id, "nas")
}

pub fn all_dropbox_delivered(conn: &Connection, ingest_id: i64) -> Result<bool> {
    stage_complete(conn, ingest_id, "dropbox")
}

pub fn all_delivered(conn: &Connection, ingest_id: i64) -> Result<bool> {
    Ok(all_nas_delivered(conn, ingest_id)? && all_dropbox_delivered(conn, ingest_id)?)
}

pub fn has_failed(conn: &Connection, ingest_id: i64) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pipeline_tasks WHERE ingest_id=?1 AND status='Failed' AND stage IN ('transcode','verify','nas')",
        params![ingest_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn waiting_nas(conn: &Connection, ingest_id: i64) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pipeline_tasks WHERE ingest_id=?1 AND status='Waiting for NAS'",
        params![ingest_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn waiting_dropbox(conn: &Connection, ingest_id: i64) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM pipeline_tasks WHERE ingest_id=?1 AND status='Waiting for Dropbox'",
        params![ingest_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

pub fn volume_name(conn: &Connection, ingest_id: i64) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT v.mount_name FROM ingests i JOIN source_volumes v ON v.id = i.source_volume_id WHERE i.id=?1",
            params![ingest_id],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn update_ingest_space_fields(conn: &Connection, ingest_id: i64, estimated: i64, staging_free: i64) -> Result<()> {
    conn.execute(
        "UPDATE ingests SET estimated_output_bytes=?1, staging_free_bytes=?2 WHERE id=?3",
        params![estimated, staging_free, ingest_id],
    )?;
    Ok(())
}

pub fn source_file_for_recording(conn: &Connection, recording_id: i64) -> Result<(Option<String>, Option<String>, Option<String>)> {
    Ok(conn.query_row(
        "SELECT sf.recorder_type, sf.recorder_serial, sf.recorder_channel
         FROM recordings r JOIN source_files sf ON sf.id = r.source_file_id WHERE r.id=?1",
        params![recording_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?)
}

pub fn unassigned_count(conn: &Connection, ingest_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM recordings WHERE ingest_id=?1 AND (classification IS NULL OR classification='' OR classification='UNKNOWN')",
        params![ingest_id],
        |r| r.get(0),
    )?)
}

pub fn total_source_bytes(conn: &Connection, ingest_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(size_bytes),0) FROM source_files WHERE ingest_id=?1",
        params![ingest_id],
        |r| r.get(0),
    )?)
}

pub fn total_duration_ms(conn: &Connection, ingest_id: i64) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(SUM(duration_ms),0) FROM source_files WHERE ingest_id=?1",
        params![ingest_id],
        |r| r.get(0),
    )?)
}
