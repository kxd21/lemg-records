use crate::models::*;
use crate::services::show_structure::{default_expected_roles, place_folder};
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};

use super::now;

pub fn migrate_show_model(conn: &Connection) -> Result<()> {
    let _ = conn.execute("ALTER TABLE shows ADD COLUMN start_date TEXT", []);
    let _ = conn.execute("ALTER TABLE shows ADD COLUMN end_date TEXT", []);
    let _ = conn.execute("ALTER TABLE recordings ADD COLUMN device_id INTEGER", []);
    let _ = conn.execute("ALTER TABLE recordings ADD COLUMN role TEXT", []);
    let _ = conn.execute("ALTER TABLE outputs ADD COLUMN recording_segment_id INTEGER", []);
    let _ = conn.execute("ALTER TABLE outputs ADD COLUMN verification_status TEXT", []);
    let _ = conn.execute("ALTER TABLE outputs ADD COLUMN output_hash TEXT", []);
    let _ = conn.execute("ALTER TABLE ingests ADD COLUMN source_volume_uuid TEXT", []);
    conn.execute(
        "UPDATE shows SET start_date = COALESCE(NULLIF(start_date,''), show_date),
                         end_date = COALESCE(NULLIF(end_date,''), show_date)
         WHERE start_date IS NULL OR start_date = '' OR end_date IS NULL OR end_date = ''",
        [],
    )?;
    conn.execute(
        "UPDATE recordings SET role = classification WHERE role IS NULL OR role = ''",
        [],
    )?;
    conn.execute(
        "UPDATE outputs SET output_hash = COALESCE(output_hash, sha256),
                         verification_status = COALESCE(verification_status, CASE WHEN verified_at IS NOT NULL THEN 'verified' ELSE 'transcoded' END)",
        [],
    )?;
    migrate_session_fk(conn)?;
    recover_false_delivered(conn)?;
    repair_recording_sessions(conn)?;
    Ok(())
}

/// Old DBs referenced `recording_sessions`; analyze writes show-owned `sessions` ids.
fn session_fk_targets_recording_sessions(conn: &Connection, table: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA foreign_key_list({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(2))?;
    for row in rows {
        if row? == "recording_sessions" {
            return Ok(true);
        }
    }
    Ok(false)
}

fn migrate_session_fk(conn: &Connection) -> Result<()> {
    let need_sf = session_fk_targets_recording_sessions(conn, "source_files")?;
    let need_rec = session_fk_targets_recording_sessions(conn, "recordings")?;
    if !need_sf && !need_rec {
        return Ok(());
    }

    // Null out session_ids that do not exist in show-owned sessions so the new FK is valid.
    conn.execute(
        "UPDATE source_files SET session_id = NULL
         WHERE session_id IS NOT NULL
           AND session_id NOT IN (SELECT id FROM sessions)",
        [],
    )?;
    conn.execute(
        "UPDATE recordings SET session_id = NULL
         WHERE session_id IS NOT NULL
           AND session_id NOT IN (SELECT id FROM sessions)",
        [],
    )?;

    conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
    if need_sf {
        conn.execute_batch(
            "
            CREATE TABLE source_files__new (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              ingest_id INTEGER NOT NULL REFERENCES ingests(id) ON DELETE CASCADE,
              session_id INTEGER REFERENCES sessions(id),
              original_path TEXT NOT NULL,
              original_filename TEXT NOT NULL,
              relative_path TEXT,
              size_bytes INTEGER NOT NULL,
              file_created_at TEXT,
              file_modified_at TEXT,
              duration_ms INTEGER,
              codec TEXT,
              width INTEGER,
              height INTEGER,
              fps TEXT,
              audio_channels INTEGER,
              audio_codec TEXT,
              timecode TEXT,
              recorder_type TEXT,
              recorder_serial TEXT,
              recorder_channel TEXT,
              fingerprint TEXT,
              probe_json TEXT
            );
            INSERT INTO source_files__new SELECT
              id, ingest_id, session_id, original_path, original_filename, relative_path, size_bytes,
              file_created_at, file_modified_at, duration_ms, codec, width, height, fps,
              audio_channels, audio_codec, timecode, recorder_type, recorder_serial, recorder_channel,
              fingerprint, probe_json
            FROM source_files;
            DROP TABLE source_files;
            ALTER TABLE source_files__new RENAME TO source_files;
            CREATE INDEX IF NOT EXISTS idx_source_files_fingerprint ON source_files(fingerprint);
            ",
        )?;
    }
    if need_rec {
        conn.execute_batch(
            "
            CREATE TABLE recordings__new (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              ingest_id INTEGER NOT NULL REFERENCES ingests(id) ON DELETE CASCADE,
              session_id INTEGER REFERENCES sessions(id),
              source_file_id INTEGER REFERENCES source_files(id),
              device_id INTEGER REFERENCES devices(id),
              role TEXT,
              classification TEXT,
              confidence REAL,
              needs_review INTEGER NOT NULL DEFAULT 1,
              classification_origin TEXT NOT NULL DEFAULT 'hint',
              evidence_json TEXT,
              sequence_index INTEGER,
              output_stem TEXT,
              technician_corrected INTEGER NOT NULL DEFAULT 0
            );
            INSERT INTO recordings__new (
              id, ingest_id, session_id, source_file_id, device_id, role, classification, confidence,
              needs_review, classification_origin, evidence_json, sequence_index, output_stem,
              technician_corrected
            )
            SELECT
              id, ingest_id, session_id, source_file_id, device_id, role, classification, confidence,
              needs_review, classification_origin, evidence_json, sequence_index, output_stem,
              technician_corrected
            FROM recordings;
            DROP TABLE recordings;
            ALTER TABLE recordings__new RENAME TO recordings;
            CREATE INDEX IF NOT EXISTS idx_recordings_session ON recordings(session_id);
            CREATE INDEX IF NOT EXISTS idx_recordings_ingest ON recordings(ingest_id);
            ",
        )?;
    }
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    Ok(())
}

/// Ingests with recordings but no pipeline tasks were incorrectly marked Delivered.
fn recover_false_delivered(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE ingests
         SET status = 'Needs Review', updated_at = ?1
         WHERE status IN ('Delivered', 'Queued', 'Paused', 'Failed', 'Analyzing')
           AND (SELECT COUNT(*) FROM recordings r WHERE r.ingest_id = ingests.id) > 0
           AND (SELECT COUNT(*) FROM pipeline_tasks t WHERE t.ingest_id = ingests.id) = 0",
        params![now()],
    )?;
    Ok(())
}

/// Re-attach recordings to Day/Room/Session from their source folder names.
fn repair_recording_sessions(conn: &Connection) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.ingest_id, i.show_id, COALESCE(NULLIF(s.start_date,''), s.show_date), sf.relative_path
         FROM recordings r
         JOIN ingests i ON i.id = r.ingest_id
         JOIN shows s ON s.id = i.show_id
         JOIN source_files sf ON sf.id = r.source_file_id
         WHERE sf.relative_path IS NOT NULL AND sf.relative_path != ''",
    )?;
    let rows: Vec<(i64, i64, i64, String, String)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    for (recording_id, _ingest_id, show_id, start_date, relative) in rows {
        let prefix = crate::services::session_grouper::top_prefix(&relative);
        let session_id = find_or_create_session(conn, show_id, &prefix, &start_date)?;
        conn.execute(
            "UPDATE recordings SET session_id=?1 WHERE id=?2 AND (session_id IS NULL OR session_id != ?1)",
            params![session_id, recording_id],
        )?;
        conn.execute(
            "UPDATE source_files SET session_id=?1
             WHERE id = (SELECT source_file_id FROM recordings WHERE id=?2)
               AND (session_id IS NULL OR session_id != ?1)",
            params![session_id, recording_id],
        )?;
    }
    Ok(())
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
    let ts = now();
    let end = if end_date.trim().is_empty() {
        start_date
    } else {
        end_date
    };
    conn.execute(
        "INSERT INTO shows (name, name_normalized, show_date, start_date, end_date, client, venue, location, technician, notes, created_at, updated_at)
         VALUES (?1,?2,?3,?3,?4,?5,?6,?7,?8,?9,?10,?10)",
        params![name, name_normalized, start_date, end, client, venue, location, technician, notes, ts],
    )?;
    let show_id = conn.last_insert_rowid();
    ensure_days(conn, show_id, start_date, end)?;
    Ok(show_id)
}

pub fn ensure_days(conn: &Connection, show_id: i64, start_date: &str, end_date: &str) -> Result<()> {
    let start = NaiveDate::parse_from_str(start_date, "%Y-%m-%d").unwrap_or(NaiveDate::from_ymd_opt(1970, 1, 1).unwrap());
    let end = NaiveDate::parse_from_str(end_date, "%Y-%m-%d").unwrap_or(start);
    let end = if end < start { start } else { end };
    let mut day = start;
    let mut n = 1i64;
    while day <= end {
        conn.execute(
            "INSERT OR IGNORE INTO show_days (show_id, date, day_number) VALUES (?1,?2,?3)",
            params![show_id, day.format("%Y-%m-%d").to_string(), n],
        )?;
        day = day.succ_opt().unwrap_or(day);
        n += 1;
        if n > 60 {
            break;
        }
    }
    Ok(())
}

pub fn find_or_create_room(conn: &Connection, show_id: i64, name: &str) -> Result<i64> {
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM rooms WHERE show_id=?1 AND name=?2",
            params![show_id, name],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let roles = serde_json::to_string(&default_expected_roles(name)).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO rooms (show_id, name, expected_roles) VALUES (?1,?2,?3)",
        params![show_id, name, roles],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn day_id_for(conn: &Connection, show_id: i64, day_number: Option<i64>, fallback_date: &str) -> Result<i64> {
    if let Some(n) = day_number {
        if let Some(id) = conn
            .query_row(
                "SELECT id FROM show_days WHERE show_id=?1 AND day_number=?2",
                params![show_id, n],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(id);
        }
        // Folder names often say "Day 2" even when the show form only spanned one calendar day.
        // Create the missing day so sessions stay separated.
        let start = conn
            .query_row(
                "SELECT COALESCE(NULLIF(start_date,''), show_date) FROM shows WHERE id=?1",
                params![show_id],
                |r| r.get::<_, String>(0),
            )
            .unwrap_or_else(|_| fallback_date.to_string());
        let start_d =
            NaiveDate::parse_from_str(&start, "%Y-%m-%d").unwrap_or_else(|_| {
                NaiveDate::parse_from_str(fallback_date, "%Y-%m-%d")
                    .unwrap_or_else(|_| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap())
            });
        let offset = (n.max(1) - 1) as i64;
        let date = start_d
            .checked_add_signed(chrono::Duration::days(offset))
            .unwrap_or(start_d)
            .format("%Y-%m-%d")
            .to_string();
        conn.execute(
            "INSERT OR IGNORE INTO show_days (show_id, date, day_number) VALUES (?1,?2,?3)",
            params![show_id, date, n],
        )?;
        if let Some(id) = conn
            .query_row(
                "SELECT id FROM show_days WHERE show_id=?1 AND day_number=?2",
                params![show_id, n],
                |r| r.get(0),
            )
            .optional()?
        {
            return Ok(id);
        }
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM show_days WHERE show_id=?1 AND date=?2",
            params![show_id, fallback_date],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    conn.query_row(
        "SELECT id FROM show_days WHERE show_id=?1 ORDER BY day_number LIMIT 1",
        params![show_id],
        |r| r.get(0),
    )
    .map_err(|_| anyhow::anyhow!("show has no days; set start and end dates"))
}

pub fn find_or_create_session(
    conn: &Connection,
    show_id: i64,
    prefix: &str,
    fallback_date: &str,
) -> Result<i64> {
    let placed = place_folder(prefix);
    let room_id = find_or_create_room(conn, show_id, &placed.room_name)?;
    let day_id = day_id_for(conn, show_id, placed.day_number, fallback_date)?;
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM sessions WHERE show_id=?1 AND room_id=?2 AND show_day_id=?3 AND title=?4",
            params![show_id, room_id, day_id, placed.session_title],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    let ts = now();
    conn.execute(
        "INSERT INTO sessions (show_id, show_day_id, room_id, title, created_at, updated_at)
         VALUES (?1,?2,?3,?4,?5,?5)",
        params![show_id, day_id, room_id, placed.session_title, ts],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_shows(conn: &Connection) -> Result<Vec<ShowListItem>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, COALESCE(NULLIF(start_date,''), show_date), COALESCE(NULLIF(end_date,''), show_date), client, venue
         FROM shows ORDER BY id DESC LIMIT 50",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, start_date, end_date, client, venue) = row?;
        let health = health_counts(conn, id).unwrap_or((0, 0, 0));
        out.push(ShowListItem {
            id,
            name,
            start_date,
            end_date,
            client,
            venue,
            expected: health.0,
            received: health.1,
            missing: health.2,
        });
    }
    Ok(out)
}

fn health_counts(conn: &Connection, show_id: i64) -> Result<(i64, i64, i64)> {
    let health = show_health(conn, show_id)?;
    Ok((health.expected, health.received, health.missing.len() as i64))
}

pub fn show_health(conn: &Connection, show_id: i64) -> Result<ShowHealth> {
    let show = super::load_show(conn, show_id)?;
    let ingests = super::list_ingest_items(conn, &format!("WHERE i.show_id = {show_id}"), 40)?;
    let mut days_stmt = conn.prepare(
        "SELECT id, date, day_number FROM show_days WHERE show_id=?1 ORDER BY day_number",
    )?;
    let day_rows: Vec<(i64, String, i64)> = days_stmt
        .query_map(params![show_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<Vec<_>, _>>()?;

    let mut days = Vec::new();
    let mut missing = Vec::new();
    let mut expected = 0i64;
    let mut received = 0i64;

    for (day_id, date, day_number) in day_rows {
        let rooms = rooms_for_day(conn, show_id, day_id)?;
        let mut health_rooms = Vec::new();
        for (room_id, room_name, roles) in rooms {
            let sessions = sessions_for(conn, show_id, day_id, room_id)?;
            let mut health_sessions = Vec::new();
            for (session_id, title) in sessions {
                let got = roles_present(conn, session_id)?;
                let mut slots = Vec::new();
                for role in &roles {
                    expected += 1;
                    if let Some((rid, ingest_id, source_name)) = got.iter().find(|(r, _, _, _)| r == role).map(|(_, id, ing, src)| (*id, *ing, src.clone()))
                    {
                        received += 1;
                        slots.push(HealthSlot {
                            role: role.clone(),
                            status: "received".into(),
                            recording_id: Some(rid),
                            ingest_id,
                            source_name,
                        });
                    } else {
                        missing.push(MissingRecording {
                            day: date.clone(),
                            room: room_name.clone(),
                            session: title.clone(),
                            role: role.clone(),
                        });
                        slots.push(HealthSlot {
                            role: role.clone(),
                            status: "missing".into(),
                            recording_id: None,
                            ingest_id: None,
                            source_name: None,
                        });
                    }
                }
                health_sessions.push(HealthSession {
                    id: session_id,
                    title,
                    slots,
                });
            }
            if !health_sessions.is_empty() {
                health_rooms.push(HealthRoom {
                    id: room_id,
                    name: room_name,
                    sessions: health_sessions,
                });
            }
        }
        days.push(HealthDay {
            id: day_id,
            date,
            day_number,
            rooms: health_rooms,
        });
    }

    Ok(ShowHealth {
        show,
        days,
        ingests,
        expected,
        received,
        missing,
    })
}

fn rooms_for_day(conn: &Connection, show_id: i64, day_id: i64) -> Result<Vec<(i64, String, Vec<String>)>> {
    let mut stmt = conn.prepare(
        "SELECT DISTINCT r.id, r.name, r.expected_roles
         FROM rooms r
         JOIN sessions s ON s.room_id = r.id
         WHERE r.show_id=?1 AND s.show_day_id=?2
         ORDER BY r.name",
    )?;
    let rows = stmt.query_map(params![show_id, day_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, roles_json) = row?;
        let mut roles: Vec<String> = roles_json
            .as_deref()
            .and_then(|s| serde_json::from_str(s).ok())
            .unwrap_or_else(|| default_expected_roles(&name));
        if roles.is_empty() {
            roles = default_expected_roles(&name);
        }
        out.push((id, name, roles));
    }
    Ok(out)
}

fn sessions_for(conn: &Connection, show_id: i64, day_id: i64, room_id: i64) -> Result<Vec<(i64, String)>> {
    let mut stmt = conn.prepare(
        "SELECT id, title FROM sessions WHERE show_id=?1 AND show_day_id=?2 AND room_id=?3 ORDER BY title",
    )?;
    let rows = stmt.query_map(params![show_id, day_id, room_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn roles_present(conn: &Connection, session_id: i64) -> Result<Vec<(String, i64, Option<i64>, Option<String>)>> {
    let mut stmt = conn.prepare(
        "SELECT COALESCE(r.role, r.classification), r.id, r.ingest_id, v.mount_name
         FROM recordings r
         LEFT JOIN ingests i ON i.id = r.ingest_id
         LEFT JOIN source_volumes v ON v.id = i.source_volume_id
         WHERE r.session_id=?1 AND COALESCE(r.role, r.classification) IS NOT NULL",
    )?;
    let rows = stmt.query_map(params![session_id], |r| {
        Ok((
            r.get::<_, Option<String>>(0)?.unwrap_or_default(),
            r.get::<_, i64>(1)?,
            r.get::<_, Option<i64>>(2)?,
            r.get::<_, Option<String>>(3)?,
        ))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn insert_segment(
    conn: &Connection,
    recording_id: i64,
    source_file_id: i64,
    source_path: &str,
    relative_path: &str,
    duration_ms: Option<i64>,
    start_timecode: Option<&str>,
    source_hash: Option<&str>,
    size_bytes: i64,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO recording_segments (recording_id, source_file_id, source_path, relative_path, duration_ms, start_timecode, source_hash, size_bytes)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            recording_id,
            source_file_id,
            source_path,
            relative_path,
            duration_ms,
            start_timecode,
            source_hash,
            size_bytes
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn upsert_device(conn: &Connection, recorder_type: Option<&str>, serial: Option<&str>) -> Result<Option<i64>> {
    let Some(serial) = serial.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM devices WHERE IFNULL(recorder_type,'') = IFNULL(?1,'') AND serial=?2",
            params![recorder_type, serial],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(Some(id));
    }
    conn.execute(
        "INSERT INTO devices (serial, recorder_type, friendly_name) VALUES (?1,?2,?3)",
        params![serial, recorder_type, serial],
    )?;
    Ok(Some(conn.last_insert_rowid()))
}
