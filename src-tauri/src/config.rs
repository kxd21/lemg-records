use crate::models::Classification;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncodingPreset {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub video_codec: String,
    pub audio_codec: String,
    pub audio_hz: u32,
    pub crf: u32,
    pub video_bitrate: String,
    pub pad: bool,
    pub preserve_fps: bool,
    pub hwaccel: bool,
    /// "stereo" (default downmix) or "preserve" (keep source channel count).
    #[serde(default = "default_audio_mode")]
    pub audio_mode: String,
}

fn default_audio_mode() -> String {
    "stereo".into()
}

fn default_space_reserve() -> u64 {
    100 * 1024 * 1024 * 1024
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub staging_root: Option<String>,
    pub nas_root: String,
    pub nas_folder_template: String,
    pub dropbox_folder_template: String,
    pub filename_template: String,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    /// Only when it differs from the one built into the app.
    #[serde(default)]
    pub dropbox_app_key: String,
    pub concurrent_transcodes: u32,
    pub space_headroom_percent: u32,
    /// Fixed free-space floor beyond percentage headroom (default 100 GB).
    #[serde(default = "default_space_reserve")]
    pub space_safety_reserve_bytes: u64,
    pub media_extensions: Vec<String>,
    pub classifications: Vec<Classification>,
    pub confidence_high: f64,
    pub confidence_medium: f64,
    pub encoding: EncodingPreset,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            staging_root: None,
            nas_root: String::new(),
            nas_folder_template: "{nas_root}/{year}/{quarter}/{show_name}/Records/{session}/{type}".into(),
            dropbox_folder_template: "/Shows/{year}/{quarter}/{show_name}/Records/{session}/{type}".into(),
            filename_template: "{show}_{date}_{session}_{type}_{seq}".into(),
            ffmpeg_path: String::new(),
            ffprobe_path: String::new(),
            dropbox_app_key: std::env::var("DROPBOX_APP_KEY").unwrap_or_default(),
            concurrent_transcodes: 1,
            space_headroom_percent: 20,
            space_safety_reserve_bytes: 100 * 1024 * 1024 * 1024, // 100 GB
            media_extensions: vec![
                ".mov".into(),
                ".mp4".into(),
                ".mxf".into(),
                ".mkv".into(),
                ".avi".into(),
                ".mts".into(),
                ".m2ts".into(),
                ".braw".into(),
            ],
            classifications: default_classifications(),
            confidence_high: 0.90,
            confidence_medium: 0.60,
            encoding: EncodingPreset {
                id: "standard_1080p_archive".into(),
                width: 1920,
                height: 1080,
                video_codec: "h264".into(),
                audio_codec: "aac".into(),
                audio_hz: 48000,
                crf: 18,
                video_bitrate: "12M".into(),
                pad: true,
                preserve_fps: true,
                hwaccel: true,
                audio_mode: "stereo".into(),
            },
        }
    }
}

pub fn default_classifications() -> Vec<Classification> {
    let mut out = vec![
        Classification {
            id: "GFX".into(),
            label: "GFX".into(),
            output_token: "GFX".into(),
            folder: "GFX".into(),
        },
        Classification {
            id: "ISO".into(),
            label: "ISO / PGM".into(),
            output_token: "ISO".into(),
            folder: "ISO".into(),
        },
        Classification {
            id: "PGM".into(),
            label: "PGM".into(),
            output_token: "PGM".into(),
            folder: "PGM".into(),
        },
        Classification {
            id: "AUDIO".into(),
            label: "Audio".into(),
            output_token: "AUDIO".into(),
            folder: "AUDIO".into(),
        },
        Classification {
            id: "SLATE".into(),
            label: "Slate".into(),
            output_token: "SLATE".into(),
            folder: "SLATE".into(),
        },
        Classification {
            id: "WIDE".into(),
            label: "Wide".into(),
            output_token: "WIDE".into(),
            folder: "WIDE".into(),
        },
        Classification {
            id: "MULTIVIEW".into(),
            label: "Multiview".into(),
            output_token: "MULTIVIEW".into(),
            folder: "MULTIVIEW".into(),
        },
    ];
    for n in 1..=12 {
        out.push(Classification {
            id: format!("CAM{n:02}"),
            label: format!("CAM {n}"),
            output_token: format!("CAM{n:02}"),
            folder: "CAM".into(),
        });
    }
    out
}

/// Sanitize a free-typed role into a stable catalog id (e.g. "Cam 5" → "CAM05").
pub fn normalize_classification_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let compact: String = upper
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if compact.is_empty() || compact == "UNKNOWN" {
        return None;
    }
    if let Some(rest) = compact.strip_prefix("CAM") {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=99).contains(&n) {
                return Some(format!("CAM{n:02}"));
            }
        }
    }
    Some(compact)
}

impl AppConfig {
    pub fn load(path: &Path) -> Self {
        let mut cfg = match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                log::warn!("invalid config.json ({e}); using defaults");
                Self::default()
            }),
            Err(_) => Self::default(),
        };
        cfg.ensure_catalog();
        cfg
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// An app key names the app to Dropbox and isn't a secret. Release builds
    /// carry LEMG's, so coworkers never see or type one.
    pub fn dropbox_key(&self) -> String {
        let own = self.dropbox_app_key.trim();
        if own.is_empty() { option_env!("LEMG_DROPBOX_APP_KEY").unwrap_or("").trim().to_string() } else { own.to_string() }
    }

    /// Merge missing built-in types and upgrade default templates to include `{session}` / `{quarter}`.
    pub fn ensure_catalog(&mut self) {
        if self.filename_template == "{show}_{date}_{type}_{seq}" {
            self.filename_template = "{show}_{date}_{session}_{type}_{seq}".into();
        }
        let nas_targets = [
            "{nas_root}/{year}/{show_name}/Records/{type}",
            "{nas_root}/{year}/{show_name}/Records/{session}/{type}",
            "{nas_root}/{year}/{quarter}/{show_name}/Records/{type}",
        ];
        if nas_targets.iter().any(|t| self.nas_folder_template == *t)
            || (self.nas_folder_template.contains("{year}") && !self.nas_folder_template.contains("{quarter}"))
        {
            self.nas_folder_template =
                "{nas_root}/{year}/{quarter}/{show_name}/Records/{session}/{type}".into();
        }
        let dbx_targets = [
            "/Shows/{year}/{show_name}/Records/{type}",
            "/Shows/{year}/{show_name}/Records/{session}/{type}",
            "/Shows/{year}/{quarter}/{show_name}/Records/{type}",
        ];
        if dbx_targets.iter().any(|t| self.dropbox_folder_template == *t)
            || (self.dropbox_folder_template.contains("{year}")
                && !self.dropbox_folder_template.contains("{quarter}"))
        {
            self.dropbox_folder_template =
                "/Shows/{year}/{quarter}/{show_name}/Records/{session}/{type}".into();
        }
        for d in default_classifications() {
            if !self.classifications.iter().any(|c| c.id == d.id) {
                self.classifications.push(d);
            }
        }
        self.classifications.sort_by(|a, b| a.label.cmp(&b.label));
    }

    pub fn ensure_classification(&mut self, id: &str, label: Option<&str>) {
        if self.classifications.iter().any(|c| c.id == id) {
            return;
        }
        let label = label.unwrap_or(id).to_string();
        let folder = if id.starts_with("CAM") {
            "CAM".into()
        } else {
            id.to_string()
        };
        self.classifications.push(Classification {
            id: id.to_string(),
            label,
            output_token: id.to_string(),
            folder,
        });
        self.classifications.sort_by(|a, b| a.label.cmp(&b.label));
    }

    pub fn is_media_file(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|ext| {
                let dotted = format!(".{}", ext.to_ascii_lowercase());
                self.media_extensions.iter().any(|e| e == &dotted)
            })
            .unwrap_or(false)
    }

    pub fn classification_ids(&self) -> Vec<String> {
        self.classifications.iter().map(|c| c.id.clone()).collect()
    }

    pub fn folder_for_type(&self, classification: &str) -> String {
        self.classifications
            .iter()
            .find(|c| c.id == classification)
            .map(|c| c.folder.clone())
            .unwrap_or_else(|| classification.to_string())
    }

    pub fn token_for_type(&self, classification: &str) -> String {
        self.classifications
            .iter()
            .find(|c| c.id == classification)
            .map(|c| c.output_token.clone())
            .unwrap_or_else(|| classification.to_string())
    }
}

pub fn render_template(template: &str, values: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (key, value) in values {
        out = out.replace(&format!("{{{key}}}"), value);
    }
    out
}

pub fn config_path(app_data: &Path) -> PathBuf {
    app_data.join("config.json")
}
