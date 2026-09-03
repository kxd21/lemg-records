use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Classification {
    pub id: String,
    pub label: String,
    pub output_token: String,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecorderMatch {
    pub recorder_type: String,
    pub label: String,
    pub serial: Option<String>,
    pub channel: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedVolume {
    pub mount_path: String,
    pub name: String,
    pub media_name: Option<String>,
    pub volume_uuid: Option<String>,
    pub serial: Option<String>,
    pub protocol: Option<String>,
    pub capacity_bytes: u64,
    pub used_bytes: u64,
    pub free_bytes: u64,
    pub is_internal: bool,
    pub is_network: bool,
    pub media_file_count: u64,
    pub media_bytes: u64,
    pub duration_ms: i64,
    pub duplicate: Option<DuplicateWarning>,
    #[serde(default)]
    pub sessions: Vec<DriveSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveSession {
    pub id: String,
    pub label: String,
    pub file_count: u64,
    pub bytes: u64,
    pub sample_names: Vec<String>,
    #[serde(default)]
    pub sample_paths: Vec<String>,
    pub first_media_at: Option<String>,
    pub last_media_at: Option<String>,
    pub already_ingested: bool,
    pub previous_show_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateWarning {
    pub previous_ingest_id: i64,
    pub previous_show_name: String,
    pub previous_show_date: String,
    pub previous_ingest_date: String,
    pub nas_status: String,
    pub dropbox_status: String,
    pub ingest_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpaceCheck {
    pub source_bytes: u64,
    pub estimated_output_bytes: u64,
    pub staging_free_bytes: u64,
    pub nas_free_bytes: Option<u64>,
    pub headroom_percent: u32,
    pub safety_reserve_bytes: u64,
    pub required_bytes: u64,
    pub staging_insufficient: bool,
    pub nas_insufficient: bool,
    pub nas_space_unknown: bool,
    pub warning: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeState {
    pub volumes: Vec<DetectedVolume>,
    pub recent_ingests: Vec<IngestListItem>,
    pub active_ingests: Vec<IngestListItem>,
    pub problems: Vec<IngestListItem>,
    pub shows: Vec<ShowListItem>,
    pub ffmpeg_ok: bool,
    pub ffmpeg_error: Option<String>,
    pub media_engine: Option<MediaEngineStatus>,
    pub dropbox_connected: bool,
    pub nas_configured: bool,
    pub nas_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaEngineStatus {
    pub healthy: bool,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_ok: bool,
    pub videotoolbox_ok: bool,
    pub h264_encode_ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestListItem {
    pub id: i64,
    pub status: String,
    pub show_name: Option<String>,
    pub show_date: Option<String>,
    pub started_at: Option<String>,
    pub last_error: Option<String>,
    pub recording_count: i64,
    pub delivered_count: i64,
    pub failed_count: i64,
    pub transcode_complete: bool,
    pub nas_complete: bool,
    pub dropbox_complete: bool,
    pub backup_verified: bool,
    pub safe_to_eject_source: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestDetail {
    pub ingest: IngestListItem,
    pub show: Option<ShowInfo>,
    pub source_mount_path: Option<String>,
    pub source_name: Option<String>,
    pub staging_path: Option<String>,
    pub space: Option<SpaceCheck>,
    pub duplicate: Option<DuplicateWarning>,
    pub recordings: Vec<RecordingDetail>,
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowInfo {
    pub id: i64,
    pub name: String,
    pub name_normalized: String,
    pub show_date: String,
    pub start_date: String,
    pub end_date: String,
    pub client: Option<String>,
    pub venue: Option<String>,
    pub location: Option<String>,
    pub technician: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowListItem {
    pub id: i64,
    pub name: String,
    pub start_date: String,
    pub end_date: String,
    pub client: Option<String>,
    pub venue: Option<String>,
    pub expected: i64,
    pub received: i64,
    pub missing: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderPlacement {
    pub day_number: Option<i64>,
    pub room_name: String,
    pub session_title: String,
    pub source_prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthSlot {
    pub role: String,
    pub status: String,
    pub recording_id: Option<i64>,
    pub ingest_id: Option<i64>,
    pub source_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthSession {
    pub id: i64,
    pub title: String,
    pub slots: Vec<HealthSlot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthRoom {
    pub id: i64,
    pub name: String,
    pub sessions: Vec<HealthSession>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthDay {
    pub id: i64,
    pub date: String,
    pub day_number: i64,
    pub rooms: Vec<HealthRoom>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissingRecording {
    pub day: String,
    pub room: String,
    pub session: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowHealth {
    pub show: ShowInfo,
    pub days: Vec<HealthDay>,
    pub ingests: Vec<IngestListItem>,
    pub expected: i64,
    pub received: i64,
    pub missing: Vec<MissingRecording>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingDetail {
    pub id: i64,
    pub source_file_id: i64,
    pub original_filename: String,
    pub original_path: String,
    pub relative_path: Option<String>,
    pub duration_ms: Option<i64>,
    pub codec: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<String>,
    pub size_bytes: i64,
    pub audio_channels: Option<i64>,
    pub audio_codec: Option<String>,
    pub is_interlaced: bool,
    pub recorded_at: Option<String>,
    pub recorded_at_source: Option<String>,
    pub source_timecode: Option<String>,
    pub recorder_type: Option<String>,
    pub recorder_label: Option<String>,
    pub recorder_serial: Option<String>,
    pub recorder_channel: Option<String>,
    pub classification: Option<String>,
    pub confidence: Option<f64>,
    pub needs_review: bool,
    pub classification_origin: String,
    pub evidence: Vec<Evidence>,
    pub sequence_index: Option<i64>,
    pub output_stem: Option<String>,
    pub output_filename: Option<String>,
    pub sha256: Option<String>,
    pub session_id: Option<i64>,
    pub session_title: Option<String>,
    pub room_name: Option<String>,
    pub day_date: Option<String>,
    pub overall_status: String,
    pub transcode: TaskView,
    pub verify: TaskView,
    pub nas: TaskView,
    pub dropbox: TaskView,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskView {
    pub id: Option<i64>,
    pub stage: String,
    pub status: String,
    pub percent: f64,
    pub rate_bps: Option<f64>,
    pub eta_seconds: Option<i64>,
    pub error: Option<String>,
    pub remote_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewFrame {
    pub timestamp_ms: i64,
    pub data_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmitShowRequest {
    pub mount_path: String,
    pub name: String,
    #[serde(default)]
    pub show_date: String,
    #[serde(default)]
    pub start_date: String,
    #[serde(default)]
    pub end_date: String,
    pub client: Option<String>,
    pub venue: Option<String>,
    pub location: Option<String>,
    pub technician: Option<String>,
    pub notes: Option<String>,
    pub acknowledge_duplicate: bool,
    #[serde(default)]
    pub selected_prefixes: Vec<String>,
    pub existing_show_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskProgressEvent {
    pub ingest_id: i64,
    pub recording_id: i64,
    pub stage: String,
    pub status: String,
    pub percent: f64,
    pub rate_bps: Option<f64>,
    pub eta_seconds: Option<i64>,
}
