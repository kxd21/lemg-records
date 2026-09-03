import { invoke } from "@tauri-apps/api/core";

export interface Classification {
  id: string;
  label: string;
  output_token: string;
  folder: string;
}

export interface Evidence {
  kind: string;
  detail: string;
}

export interface DuplicateWarning {
  previous_ingest_id: number;
  previous_show_name: string;
  previous_show_date: string;
  previous_ingest_date: string;
  nas_status: string;
  dropbox_status: string;
  ingest_status: string;
}

export interface DetectedVolume {
  mount_path: string;
  name: string;
  media_name?: string | null;
  volume_uuid?: string | null;
  serial?: string | null;
  protocol?: string | null;
  capacity_bytes: number;
  used_bytes: number;
  free_bytes: number;
  is_internal: boolean;
  is_network: boolean;
  media_file_count: number;
  media_bytes: number;
  duration_ms: number;
  duplicate?: DuplicateWarning | null;
  sessions?: DriveSession[];
}

export interface DriveSession {
  id: string;
  label: string;
  file_count: number;
  bytes: number;
  sample_names: string[];
  sample_paths: string[];
  first_media_at?: string | null;
  last_media_at?: string | null;
  already_ingested: boolean;
  previous_show_name?: string | null;
}

export interface SpaceCheck {
  source_bytes: number;
  estimated_output_bytes: number;
  staging_free_bytes: number;
  nas_free_bytes?: number | null;
  headroom_percent: number;
  safety_reserve_bytes: number;
  required_bytes: number;
  staging_insufficient: boolean;
  nas_insufficient: boolean;
  nas_space_unknown: boolean;
  warning: boolean;
  message: string;
}

export interface IngestListItem {
  id: number;
  status: string;
  show_name?: string | null;
  show_date?: string | null;
  started_at?: string | null;
  last_error?: string | null;
  recording_count: number;
  delivered_count: number;
  failed_count: number;
  transcode_complete: boolean;
  nas_complete: boolean;
  dropbox_complete: boolean;
  backup_verified: boolean;
  safe_to_eject_source: boolean;
}

export interface ShowListItem {
  id: number;
  name: string;
  start_date: string;
  end_date: string;
  client?: string | null;
  venue?: string | null;
  expected: number;
  received: number;
  missing: number;
}

export interface ShowInfo {
  id: number;
  name: string;
  name_normalized: string;
  show_date: string;
  start_date: string;
  end_date: string;
  client?: string | null;
  venue?: string | null;
  location?: string | null;
  technician?: string | null;
  notes?: string | null;
}

export interface HealthSlot {
  role: string;
  status: string;
  recording_id?: number | null;
  ingest_id?: number | null;
  source_name?: string | null;
}

export interface HealthSession {
  id: number;
  title: string;
  slots: HealthSlot[];
}

export interface HealthRoom {
  id: number;
  name: string;
  sessions: HealthSession[];
}

export interface HealthDay {
  id: number;
  date: string;
  day_number: number;
  rooms: HealthRoom[];
}

export interface MissingRecording {
  day: string;
  room: string;
  session: string;
  role: string;
}

export interface ShowHealth {
  show: ShowInfo;
  days: HealthDay[];
  ingests: IngestListItem[];
  expected: number;
  received: number;
  missing: MissingRecording[];
}

export interface HomeState {
  volumes: DetectedVolume[];
  recent_ingests: IngestListItem[];
  active_ingests: IngestListItem[];
  problems: IngestListItem[];
  shows: ShowListItem[];
  ffmpeg_ok: boolean;
  ffmpeg_error?: string | null;
  media_engine?: {
    healthy: boolean;
    ffmpeg_version?: string | null;
    ffprobe_ok: boolean;
    videotoolbox_ok: boolean;
    h264_encode_ok: boolean;
    message: string;
  } | null;
  dropbox_connected: boolean;
  nas_configured: boolean;
  nas_available: boolean;
}

export interface TaskView {
  id?: number | null;
  stage: string;
  status: string;
  percent: number;
  rate_bps?: number | null;
  eta_seconds?: number | null;
  error?: string | null;
  remote_path?: string | null;
}

export interface RecordingDetail {
  id: number;
  source_file_id: number;
  original_filename: string;
  original_path: string;
  relative_path?: string | null;
  duration_ms?: number | null;
  codec?: string | null;
  width?: number | null;
  height?: number | null;
  fps?: string | null;
  size_bytes: number;
  audio_channels?: number | null;
  audio_codec?: string | null;
  is_interlaced?: boolean;
  recorded_at?: string | null;
  recorded_at_source?: string | null;
  source_timecode?: string | null;
  recorder_type?: string | null;
  recorder_label?: string | null;
  recorder_serial?: string | null;
  recorder_channel?: string | null;
  classification?: string | null;
  confidence?: number | null;
  needs_review: boolean;
  classification_origin: string;
  evidence: Evidence[];
  sequence_index?: number | null;
  output_stem?: string | null;
  output_filename?: string | null;
  sha256?: string | null;
  session_id?: number | null;
  session_title?: string | null;
  room_name?: string | null;
  day_date?: string | null;
  overall_status: string;
  transcode: TaskView;
  verify: TaskView;
  nas: TaskView;
  dropbox: TaskView;
}

export interface IngestDetail {
  ingest: IngestListItem;
  show?: ShowInfo | null;
  source_mount_path?: string | null;
  source_name?: string | null;
  staging_path?: string | null;
  space?: SpaceCheck | null;
  duplicate?: DuplicateWarning | null;
  recordings: RecordingDetail[];
  paused: boolean;
}

export interface AppConfig {
  staging_root?: string | null;
  nas_root: string;
  nas_folder_template: string;
  dropbox_folder_template: string;
  filename_template: string;
  ffmpeg_path: string;
  ffprobe_path: string;
  dropbox_app_key: string;
  dropbox_app_secret?: string;
  concurrent_transcodes: number;
  space_headroom_percent: number;
  media_extensions: string[];
  classifications: Classification[];
  confidence_high: number;
  confidence_medium: number;
  encoding: {
    id: string;
    width: number;
    height: number;
    video_codec: string;
    audio_codec: string;
    audio_hz: number;
    crf: number;
    video_bitrate: string;
    pad: boolean;
    preserve_fps: boolean;
    hwaccel: boolean;
    audio_mode?: string;
  };
}

export interface PreviewFrame {
  timestamp_ms: number;
  data_url: string;
}

export interface NasProbe {
  configured: boolean;
  available: boolean;
  writable: boolean;
  path: string;
  free_bytes?: number | null;
  message: string;
}

export interface DropboxProbe {
  connected: boolean;
  account?: string | null;
  email?: string | null;
  message: string;
  redirect_uri: string;
}

export interface MountedShare {
  path: string;
  name: string;
  protocol: string;
  is_network: boolean;
}

export interface NetworkServer {
  name: string;
  url: string;
}

export const api = {
  home: () => invoke<HomeState>("get_home_state"),
  config: () => invoke<AppConfig>("get_config"),
  saveConfig: (config: AppConfig) => invoke<void>("save_config", { config }),
  inspectVolume: (mountPath: string) =>
    invoke<DetectedVolume>("inspect_volume", { mountPath }),
  submitShow: (req: Record<string, unknown>) =>
    invoke<IngestDetail>("submit_show", { req }),
  listShows: () => invoke<ShowListItem[]>("list_shows"),
  showHealth: (showId: number) => invoke<ShowHealth>("get_show_health", { showId }),
  ingest: (ingestId: number) => invoke<IngestDetail>("get_ingest", { ingestId }),
  classifications: () => invoke<Classification[]>("list_classifications"),
  updateClassification: (recordingId: number, classification: string, remember: boolean) =>
    invoke<void>("update_classification", { recordingId, classification, remember }),
  confirmReview: (ingestId: number, acknowledgeSpace: boolean) =>
    invoke<IngestDetail>("confirm_review", { ingestId, acknowledgeSpace }),
  pause: (ingestId: number) => invoke<void>("pause_ingest", { ingestId }),
  resume: (ingestId: number) => invoke<void>("resume_ingest", { ingestId }),
  cancel: (recordingId: number) => invoke<void>("cancel_recording", { recordingId }),
  retry: (taskId: number) => invoke<void>("retry_task", { taskId }),
  preview: (sourceFileId: number, ingestId: number) =>
    invoke<PreviewFrame[]>("preview_frames", { sourceFileId, ingestId }),
  previewVolumeFile: (mountPath: string, relativePath: string) =>
    invoke<PreviewFrame[]>("preview_volume_file", { mountPath, relativePath }),
  dropboxConnect: (appKey?: string, appSecret?: string) =>
    invoke<DropboxProbe>("dropbox_connect", {
      appKey: appKey ?? null,
      appSecret: appSecret ?? null,
    }),
  dropboxDisconnect: () => invoke<DropboxProbe>("dropbox_disconnect"),
  dropboxStatus: () => invoke<DropboxProbe>("dropbox_status"),
  testNas: (nasRoot?: string) => invoke<NasProbe>("test_nas", { nasRoot: nasRoot ?? null }),
  testDropbox: () => invoke<DropboxProbe>("test_dropbox"),
  listMountedShares: () => invoke<MountedShare[]>("list_mounted_shares"),
  listSmbServers: () => invoke<NetworkServer[]>("list_smb_servers"),
  openConnectToServer: () => invoke<void>("open_connect_to_server"),
  mountNetworkUrl: (url: string) => invoke<string>("mount_network_url", { url }),
  clearRecents: () => invoke<number>("clear_recents"),
};
