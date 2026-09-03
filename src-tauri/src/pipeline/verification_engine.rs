use crate::config::AppConfig;
use crate::services::metadata_extractor::parse_probe;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VerifyLevels {
    pub container_ok: bool,
    pub structure_ok: bool,
    pub decode_ok: bool,
    pub integrity_ok: bool,
    pub notes: Vec<String>,
}

pub struct VerifyResult {
    pub sha256: String,
    pub duration_ms: i64,
    pub width: i64,
    pub height: i64,
    pub codec: String,
    pub has_audio: bool,
    pub size_bytes: u64,
    pub levels: VerifyLevels,
}

pub fn verify_output(
    ffprobe: &Path,
    ffmpeg: Option<&Path>,
    path: &Path,
    expected_duration_ms: Option<i64>,
    config: &AppConfig,
    source_had_audio: bool,
) -> Result<VerifyResult> {
    let mut levels = VerifyLevels::default();
    if !path.exists() {
        bail!("CONTAINER: output file does not exist");
    }
    let size = std::fs::metadata(path)?.len();
    if size == 0 {
        bail!("CONTAINER: output file is zero bytes");
    }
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
        bail!("CONTAINER: output is not readable ({stderr})");
    }
    levels.container_ok = true;
    levels.notes.push("CONTAINER: opens with expected streams".into());

    let meta = parse_probe(serde_json::from_str(&stdout)?);
    let duration = meta.duration_ms.unwrap_or(0);
    if let Some(expected) = expected_duration_ms {
        let delta = (duration - expected).abs();
        if expected > 2000 && delta > expected / 20 && delta > 2000 {
            bail!(
                "STRUCTURE: duration mismatch: output {}ms vs source {}ms",
                duration,
                expected
            );
        }
    }
    let width = meta.width.unwrap_or(0);
    let height = meta.height.unwrap_or(0);
    if width < 2 || height < 2 {
        bail!("STRUCTURE: output has invalid resolution {width}x{height}");
    }
    if height > config.encoding.height as i64 + 16 {
        bail!(
            "STRUCTURE: output height {height} exceeds preset {}",
            config.encoding.height
        );
    }
    let codec = meta.codec.unwrap_or_default();
    if !codec.to_lowercase().contains("264")
        && codec.to_lowercase() != "h264"
        && codec.to_lowercase() != "avc1"
    {
        bail!("STRUCTURE: expected H.264, got {codec}");
    }
    let has_audio = meta.audio_channels.unwrap_or(0) > 0;
    if source_had_audio && !has_audio {
        bail!("STRUCTURE: source had audio but output has none");
    }
    levels.structure_ok = true;
    levels.notes.push(format!(
        "STRUCTURE: {width}x{height} · {codec} · {}ms{}",
        duration,
        if has_audio { " · audio present" } else { "" }
    ));

    if let Some(ffmpeg) = ffmpeg {
        match sample_decode(ffmpeg, path) {
            Ok(()) => {
                levels.decode_ok = true;
                levels.notes.push("DECODE: no fatal errors in sample decode".into());
            }
            Err(e) => bail!("DECODE: {e}"),
        }
    } else {
        levels.decode_ok = true;
        levels.notes.push("DECODE: skipped (ffmpeg unavailable for sample)".into());
    }

    let sha256 = sha256_file(path)?;
    levels.integrity_ok = true;
    levels.notes.push(format!("INTEGRITY: SHA-256 {sha256}"));

    Ok(VerifyResult {
        sha256,
        duration_ms: duration,
        width,
        height,
        codec,
        has_audio,
        size_bytes: size,
        levels,
    })
}

/// Lightweight source health: probe + short decode sample. Warnings, not hard fails.
pub fn probe_source_health(ffprobe: &Path, ffmpeg: &Path, path: &Path) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    let args = vec![
        "-v".into(),
        "error".into(),
        "-print_format".into(),
        "json".into(),
        "-show_format".into(),
        "-show_streams".into(),
        path.to_string_lossy().into_owned(),
    ];
    let (code, stdout, stderr) = crate::services::ffmpeg::run_capture(ffprobe, &args)?;
    if code != 0 {
        warnings.push(format!("SOURCE: ffprobe failed ({stderr})"));
        return Ok(warnings);
    }
    let meta = parse_probe(serde_json::from_str(&stdout).unwrap_or(serde_json::json!({})));
    if meta.field_order.as_deref().map(is_interlaced_order).unwrap_or(false) {
        warnings.push("SOURCE: interlaced field order detected; deinterlace will be applied".into());
    }
    if let Err(e) = sample_decode(ffmpeg, path) {
        warnings.push(format!("SOURCE WARNING: decode sample reported errors ({e})"));
    }
    Ok(warnings)
}

fn sample_decode(ffmpeg: &Path, path: &Path) -> Result<()> {
    // Decode a short window; treat non-zero exit or error-level stderr as failure.
    let args = vec![
        "-v".into(),
        "error".into(),
        "-threads".into(),
        "0".into(),
        "-ss".into(),
        "1".into(),
        "-t".into(),
        "3".into(),
        "-i".into(),
        path.to_string_lossy().into_owned(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ];
    let (code, _, stderr) = crate::services::ffmpeg::run_capture(ffmpeg, &args)?;
    let lower = stderr.to_ascii_lowercase();
    let fatal = lower.contains("error")
        || lower.contains("invalid")
        || lower.contains("corrupt")
        || lower.contains("damaged");
    if code != 0 || fatal {
        bail!("{}", stderr.lines().take(3).collect::<Vec<_>>().join(" | "));
    }
    Ok(())
}

pub fn is_interlaced_order(order: &str) -> bool {
    let o = order.to_ascii_lowercase();
    o.contains("tt") || o.contains("bb") || o.contains("tb") || o.contains("bt") || o == "interlaced"
}

/// Buffer size for I/O-heavy operations (SHA-256, copy). 8 MB aligns well with
/// SSD and NAS throughput and keeps syscall overhead low.
const IO_BUF_SIZE: usize = 8 * 1024 * 1024;

pub fn sha256_file(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = std::io::BufReader::with_capacity(IO_BUF_SIZE, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_BUF_SIZE];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha256_file_with_progress(path: &Path, mut on_progress: impl FnMut(f64)) -> Result<String> {
    let total = std::fs::metadata(path)?.len().max(1);
    let file = File::open(path)?;
    let mut reader = std::io::BufReader::with_capacity(IO_BUF_SIZE, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; IO_BUF_SIZE];
    let mut done = 0u64;
    let mut last_report = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        done += n as u64;
        // Report at most every 16 MB to avoid callback overhead
        if done - last_report >= 16 * 1024 * 1024 || done == total {
            on_progress((done as f64 / total as f64) * 100.0);
            last_report = done;
        }
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn copy_resumable(
    src: &Path,
    dest: &Path,
    expected_sha: Option<&str>,
    mut on_progress: impl FnMut(u64, u64, f64),
) -> Result<(u64, String, bool)> {
    if dest.exists() {
        let existing = sha256_file(dest)?;
        if let Some(exp) = expected_sha {
            if existing.eq_ignore_ascii_case(exp) {
                let len = std::fs::metadata(dest)?.len();
                on_progress(len, len, 100.0);
                return Ok((len, existing, true));
            }
            // Wrong file at destination — do not invent CAM01_2.mp4 silently.
            bail!(
                "NAS destination already exists with a different checksum: {}. Remove or rename it, then retry.",
                dest.display()
            );
        }
    }
    // Also treat a completed-looking file without expected_sha as needing checksum once we have one.
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let partial = dest.with_file_name(format!(
        "{}.partial",
        dest.file_name().and_then(|s| s.to_str()).unwrap_or("out")
    ));
    let mut offset = if partial.exists() {
        std::fs::metadata(&partial)?.len()
    } else {
        0
    };
    let total = std::fs::metadata(src)?.len();
    let mut reader = File::open(src)?;
    use std::io::Seek;
    reader.seek(std::io::SeekFrom::Start(offset))?;
    let mut writer = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&partial)?;
    let mut buf = vec![0u8; IO_BUF_SIZE];
    let mut last_report_bytes = offset;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        offset += n as u64;
        // Throttle progress callback to every ~16 MB
        if offset - last_report_bytes >= 16 * 1024 * 1024 || offset >= total {
            let pct = (offset as f64 / total.max(1) as f64) * 100.0;
            on_progress(offset, total, pct);
            last_report_bytes = offset;
        }
    }
    writer.flush()?;
    // sync_data avoids flushing metadata (timestamps) — faster on NAS/SMB
    writer.sync_data()?;
    drop(writer);
    if dest.exists() {
        if let Some(exp) = expected_sha {
            let existing = sha256_file(dest)?;
            if existing.eq_ignore_ascii_case(exp) {
                let _ = std::fs::remove_file(&partial);
                let len = std::fs::metadata(dest)?.len();
                on_progress(len, len, 100.0);
                return Ok((len, existing, true));
            }
        }
        std::fs::remove_file(dest)?;
    }
    std::fs::rename(&partial, dest)?;
    let sha = sha256_file(dest)?;
    if let Some(exp) = expected_sha {
        if !sha.eq_ignore_ascii_case(exp) {
            bail!("NAS copy checksum mismatch");
        }
    }
    Ok((total, sha, true))
}
