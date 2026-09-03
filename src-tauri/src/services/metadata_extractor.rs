use crate::guard::SourceGuard;
use anyhow::{bail, Result};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct MediaMetadata {
    pub duration_ms: Option<i64>,
    pub codec: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub fps: Option<String>,
    pub audio_channels: Option<i64>,
    pub audio_codec: Option<String>,
    pub audio_sample_rate: Option<i64>,
    pub field_order: Option<String>,
    pub timecode: Option<String>,
    pub recorded_at: Option<String>,
    pub tags: serde_json::Map<String, Value>,
    pub format_name: Option<String>,
    pub raw: Value,
}

pub fn probe(ffprobe: &Path, guard: &SourceGuard, file: &Path) -> Result<MediaMetadata> {
    let path = guard.assert_read_path(file)?;
    let args = vec![
        "-v".into(),
        "quiet".into(),
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        "-show_streams".into(),
        path.to_string_lossy().into_owned(),
    ];
    let (code, stdout, stderr) = crate::services::ffmpeg::run_capture(ffprobe, &args)?;
    if code != 0 {
        bail!("ffprobe failed ({code}): {stderr}");
    }
    let raw: Value = serde_json::from_str(&stdout)?;
    Ok(parse_probe(raw))
}

pub fn parse_probe(raw: Value) -> MediaMetadata {
    let mut meta = MediaMetadata {
        raw: raw.clone(),
        ..Default::default()
    };
    if let Some(format) = raw.get("format") {
        if let Some(d) = format.get("duration").and_then(|v| v.as_str()).and_then(|s| s.parse::<f64>().ok()) {
            meta.duration_ms = Some((d * 1000.0).round() as i64);
        }
        meta.format_name = format.get("format_name").and_then(|v| v.as_str()).map(|s| s.to_string());
        if let Some(Value::Object(tags)) = format.get("tags") {
            merge_tags(&mut meta.tags, tags);
            meta.timecode = tag_lookup(tags, &["timecode", "TIMECODE", "tc"]);
        }
    }
    if let Some(streams) = raw.get("streams").and_then(|v| v.as_array()) {
        if let Some(v) = streams.iter().find(|s| s.get("codec_type").and_then(|x| x.as_str()) == Some("video")) {
            meta.codec = v.get("codec_name").and_then(|x| x.as_str()).map(|s| s.to_string());
            meta.width = v.get("width").and_then(|x| x.as_i64());
            meta.height = v.get("height").and_then(|x| x.as_i64());
            meta.field_order = v
                .get("field_order")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
            meta.fps = v
                .get("avg_frame_rate")
                .and_then(|x| x.as_str())
                .map(normalize_fps);
            if let Some(Value::Object(tags)) = v.get("tags") {
                merge_tags(&mut meta.tags, tags);
                if meta.timecode.is_none() {
                    meta.timecode = tag_lookup(tags, &["timecode", "TIMECODE"]);
                }
            }
        }
        if let Some(a) = streams.iter().find(|s| s.get("codec_type").and_then(|x| x.as_str()) == Some("audio")) {
            meta.audio_codec = a.get("codec_name").and_then(|x| x.as_str()).map(|s| s.to_string());
            meta.audio_channels = a.get("channels").and_then(|x| x.as_i64());
            meta.audio_sample_rate = a
                .get("sample_rate")
                .and_then(|x| x.as_str())
                .and_then(|s| s.parse().ok())
                .or_else(|| a.get("sample_rate").and_then(|x| x.as_i64()));
        }
    }
    meta.recorded_at = tag_lookup(
        &meta.tags,
        &[
            "creation_time",
            "com.apple.quicktime.creationdate",
            "date_recorded",
            "recorded_date",
        ],
    );
    meta
}

fn normalize_fps(rate: &str) -> String {
    if let Some((n, d)) = rate.split_once('/') {
        if let (Ok(n), Ok(d)) = (n.parse::<f64>(), d.parse::<f64>()) {
            if d != 0.0 {
                let fps = n / d;
                if (fps - 23.976).abs() < 0.02 {
                    return "23.976".into();
                }
                if (fps - 29.97).abs() < 0.02 {
                    return "29.97".into();
                }
                if (fps - 59.94).abs() < 0.02 {
                    return "59.94".into();
                }
                if (fps - fps.round()).abs() < 0.01 {
                    return format!("{}", fps.round() as i64);
                }
                return format!("{fps:.3}");
            }
        }
    }
    rate.to_string()
}

fn merge_tags(into: &mut serde_json::Map<String, Value>, from: &serde_json::Map<String, Value>) {
    for (k, v) in from {
        into.insert(k.clone(), v.clone());
    }
}

fn tag_lookup(tags: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(v) = tags.get(*key).and_then(|x| x.as_str()) {
            let value = v.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
        for (k, v) in tags {
            if k.eq_ignore_ascii_case(key) {
                if let Some(value) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some(value.to_string());
                }
            }
        }
    }
    None
}

pub fn fingerprint(guard: &SourceGuard, path: &Path, size: u64, duration_ms: Option<i64>) -> Result<String> {
    let mut file = guard.open_read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    hasher.update(duration_ms.unwrap_or(0).to_le_bytes());
    let mut buf = vec![0u8; 1024 * 1024];
    let n = file.read(&mut buf)?;
    hasher.update(&buf[..n]);
    if size > 1024 * 1024 {
        file.seek(SeekFrom::End(-((1024 * 1024) as i64)))?;
        let n = file.read(&mut buf)?;
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn tags_blob(meta: &MediaMetadata) -> String {
    let mut s = String::new();
    for (k, v) in &meta.tags {
        s.push_str(k);
        s.push('=');
        s.push_str(&v.to_string());
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_recording_time_and_timecode_from_probe_tags() {
        let metadata = parse_probe(json!({
            "format": {
                "tags": {
                    "creation_time": "2026-09-03T18:42:11.000000Z"
                }
            },
            "streams": [{
                "codec_type": "video",
                "tags": {
                    "timecode": "14:42:11;00"
                }
            }]
        }));

        assert_eq!(
            metadata.recorded_at.as_deref(),
            Some("2026-09-03T18:42:11.000000Z")
        );
        assert_eq!(metadata.timecode.as_deref(), Some("14:42:11;00"));
    }
}
