PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

-- Show structure owns days / rooms / sessions.
-- Ingests hang beside that structure and only record provenance (which SSD).

CREATE TABLE IF NOT EXISTS shows (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  name_normalized TEXT NOT NULL,
  show_date TEXT NOT NULL,
  start_date TEXT NOT NULL DEFAULT '',
  end_date TEXT NOT NULL DEFAULT '',
  client TEXT,
  venue TEXT,
  location TEXT,
  technician TEXT,
  notes TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS show_days (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
  date TEXT NOT NULL,
  day_number INTEGER NOT NULL,
  UNIQUE(show_id, date),
  UNIQUE(show_id, day_number)
);

CREATE TABLE IF NOT EXISTS rooms (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  expected_roles TEXT,
  UNIQUE(show_id, name)
);

CREATE TABLE IF NOT EXISTS tracks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  UNIQUE(show_id, name)
);

-- Show-owned sessions. An SSD / ingest must never own these rows.
CREATE TABLE IF NOT EXISTS sessions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
  show_day_id INTEGER REFERENCES show_days(id),
  room_id INTEGER REFERENCES rooms(id),
  track_id INTEGER REFERENCES tracks(id),
  title TEXT NOT NULL,
  scheduled_start TEXT,
  scheduled_end TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS devices (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  serial TEXT,
  model TEXT,
  manufacturer TEXT,
  friendly_name TEXT,
  recorder_type TEXT,
  UNIQUE(recorder_type, serial)
);

CREATE TABLE IF NOT EXISTS device_assignments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  device_id INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  show_id INTEGER NOT NULL REFERENCES shows(id) ON DELETE CASCADE,
  day_id INTEGER REFERENCES show_days(id),
  room_id INTEGER REFERENCES rooms(id),
  role TEXT NOT NULL,
  effective_from TEXT,
  effective_to TEXT
);

CREATE TABLE IF NOT EXISTS source_volumes (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  volume_uuid TEXT,
  serial TEXT,
  mount_name TEXT,
  capacity_bytes INTEGER,
  protocol TEXT,
  media_name TEXT,
  first_seen_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS ingests (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  show_id INTEGER REFERENCES shows(id),
  source_volume_id INTEGER REFERENCES source_volumes(id),
  source_mount_path TEXT,
  source_volume_uuid TEXT,
  status TEXT NOT NULL,
  staging_path TEXT,
  started_at TEXT,
  completed_at TEXT,
  duplicate_of_ingest_id INTEGER REFERENCES ingests(id),
  duplicate_acknowledged INTEGER NOT NULL DEFAULT 0,
  estimated_output_bytes INTEGER,
  staging_free_bytes INTEGER,
  nas_free_bytes INTEGER,
  space_warning INTEGER NOT NULL DEFAULT 0,
  space_acknowledged INTEGER NOT NULL DEFAULT 0,
  last_error TEXT,
  selected_prefixes TEXT,
  hidden_from_recent INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

-- Deprecated: ingest-scoped labels. Prefer show-owned `sessions`.
CREATE TABLE IF NOT EXISTS recording_sessions (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ingest_id INTEGER NOT NULL REFERENCES ingests(id) ON DELETE CASCADE,
  label TEXT,
  window_start TEXT,
  window_end TEXT,
  technician_confirmed INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS source_files (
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

-- Recordings belong to a show session; ingest_id is provenance only.
CREATE TABLE IF NOT EXISTS recordings (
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

CREATE TABLE IF NOT EXISTS recording_segments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  recording_id INTEGER NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  source_file_id INTEGER REFERENCES source_files(id),
  source_path TEXT NOT NULL,
  relative_path TEXT,
  duration_ms INTEGER,
  start_timecode TEXT,
  source_hash TEXT,
  size_bytes INTEGER
);

CREATE TABLE IF NOT EXISTS pipeline_tasks (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  recording_id INTEGER NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  ingest_id INTEGER NOT NULL REFERENCES ingests(id) ON DELETE CASCADE,
  stage TEXT NOT NULL,
  status TEXT NOT NULL,
  progress_bytes INTEGER DEFAULT 0,
  total_bytes INTEGER,
  percent REAL DEFAULT 0,
  rate_bps REAL,
  eta_seconds INTEGER,
  attempt_count INTEGER NOT NULL DEFAULT 0,
  checkpoint_json TEXT,
  error TEXT,
  started_at TEXT,
  updated_at TEXT
);

CREATE TABLE IF NOT EXISTS outputs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  recording_id INTEGER NOT NULL UNIQUE REFERENCES recordings(id) ON DELETE CASCADE,
  recording_segment_id INTEGER REFERENCES recording_segments(id),
  staging_path TEXT NOT NULL,
  filename TEXT NOT NULL,
  sha256 TEXT,
  output_hash TEXT,
  codec TEXT,
  width INTEGER,
  height INTEGER,
  duration_ms INTEGER,
  size_bytes INTEGER,
  has_audio INTEGER,
  verification_status TEXT,
  verified_at TEXT
);

CREATE TABLE IF NOT EXISTS device_profiles (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  recorder_type TEXT NOT NULL,
  serial TEXT,
  channel TEXT,
  mapped_classification TEXT NOT NULL,
  remembered INTEGER NOT NULL DEFAULT 1,
  confirmed_by TEXT,
  confirmed_at TEXT NOT NULL
);

-- Local, explainable training examples captured from technician corrections.
-- One recording contributes one vote per stable feature; changing a correction
-- replaces that vote instead of counting the same file twice.
CREATE TABLE IF NOT EXISTS classification_feedback (
  recording_id INTEGER NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  feature_key TEXT NOT NULL,
  classification TEXT NOT NULL,
  confirmed_at TEXT NOT NULL,
  PRIMARY KEY(recording_id, feature_key)
);

CREATE TABLE IF NOT EXISTS delivery_receipts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  recording_id INTEGER NOT NULL REFERENCES recordings(id) ON DELETE CASCADE,
  destination TEXT NOT NULL,
  remote_path TEXT,
  bytes INTEGER,
  checksum_match INTEGER,
  completed_at TEXT
);

CREATE TABLE IF NOT EXISTS deliveries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  output_id INTEGER NOT NULL REFERENCES outputs(id) ON DELETE CASCADE,
  destination TEXT NOT NULL,
  status TEXT NOT NULL,
  remote_path TEXT,
  bytes INTEGER,
  checksum_match INTEGER,
  completed_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_ingests_status ON ingests(status);
CREATE INDEX IF NOT EXISTS idx_tasks_status ON pipeline_tasks(status, stage);
CREATE INDEX IF NOT EXISTS idx_source_files_fingerprint ON source_files(fingerprint);
CREATE INDEX IF NOT EXISTS idx_volumes_uuid ON source_volumes(volume_uuid);
CREATE UNIQUE INDEX IF NOT EXISTS idx_tasks_recording_stage ON pipeline_tasks(recording_id, stage);
CREATE UNIQUE INDEX IF NOT EXISTS idx_profiles_identity ON device_profiles(recorder_type, serial, channel);
CREATE INDEX IF NOT EXISTS idx_classification_feedback_feature ON classification_feedback(feature_key, classification);
CREATE INDEX IF NOT EXISTS idx_sessions_show ON sessions(show_id);
CREATE INDEX IF NOT EXISTS idx_recordings_session ON recordings(session_id);
CREATE INDEX IF NOT EXISTS idx_recordings_ingest ON recordings(ingest_id);
CREATE INDEX IF NOT EXISTS idx_segments_recording ON recording_segments(recording_id);
CREATE INDEX IF NOT EXISTS idx_deliveries_output ON deliveries(output_id);
