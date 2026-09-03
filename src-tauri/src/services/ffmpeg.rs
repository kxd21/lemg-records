use crate::config::AppConfig;
use crate::paths::AppPaths;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub fn find_binary(configured: &str, names: &[&str], resource_dir: &Path) -> Result<PathBuf> {
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        if p.exists() {
            return Ok(p);
        }
        bail!("configured binary not found: {configured}");
    }
    for name in names {
        let bundled = resource_dir.join(name);
        if bundled.exists() {
            return Ok(bundled);
        }
    }
    let candidates = [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
    ];
    for name in names {
        for dir in candidates {
            let p = Path::new(dir).join(name);
            if p.exists() {
                return Ok(p);
            }
        }
        if let Ok(path) = which(name) {
            return Ok(path);
        }
    }
    bail!(
        "{} not found. Install FFmpeg or set the path in Settings.",
        names.first().copied().unwrap_or("binary")
    )
}

fn which(name: &str) -> Result<PathBuf> {
    let output = Command::new("/usr/bin/which").arg(name).output()?;
    if output.status.success() {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !s.is_empty() {
            return Ok(PathBuf::from(s));
        }
    }
    bail!("not on PATH: {name}")
}

pub fn ffmpeg_path(config: &AppConfig, paths: &AppPaths) -> Result<PathBuf> {
    find_binary(&config.ffmpeg_path, &["ffmpeg"], &paths.resource_dir)
}

pub fn ffprobe_path(config: &AppConfig, paths: &AppPaths) -> Result<PathBuf> {
    find_binary(&config.ffprobe_path, &["ffprobe"], &paths.resource_dir)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaEngineReport {
    pub healthy: bool,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_ok: bool,
    pub videotoolbox_ok: bool,
    pub h264_encode_ok: bool,
    pub message: String,
}

/// Strict startup validation. Ingest must refuse when `healthy` is false.
pub fn probe_media_engine(config: &AppConfig, paths: &AppPaths) -> MediaEngineReport {
    let ffmpeg = match ffmpeg_path(config, paths) {
        Ok(p) => p,
        Err(e) => {
            return MediaEngineReport {
                healthy: false,
                ffmpeg_path: None,
                ffprobe_path: None,
                ffmpeg_version: None,
                ffprobe_ok: false,
                videotoolbox_ok: false,
                h264_encode_ok: false,
                message: format!("FFmpeg missing: {e}"),
            };
        }
    };
    let ffprobe = match ffprobe_path(config, paths) {
        Ok(p) => p,
        Err(e) => {
            return MediaEngineReport {
                healthy: false,
                ffmpeg_path: Some(ffmpeg.display().to_string()),
                ffprobe_path: None,
                ffmpeg_version: None,
                ffprobe_ok: false,
                videotoolbox_ok: false,
                h264_encode_ok: false,
                message: format!("ffprobe missing: {e}"),
            };
        }
    };

    let version = version_line(&ffmpeg).unwrap_or_else(|_| "unknown".into());
    let ffprobe_ok = version_line(&ffprobe).is_ok();

    let vt = encode_smoke(&ffmpeg, true).is_ok();
    let soft = encode_smoke(&ffmpeg, false).is_ok();
    let h264_ok = vt || soft;
    let healthy = ffprobe_ok && h264_ok;
    let message = if !ffprobe_ok {
        "ffprobe did not report a version".into()
    } else if !h264_ok {
        "H.264 encode smoke test failed (VideoToolbox and libx264)".into()
    } else if vt {
        format!("FFmpeg {version} · VideoToolbox OK · H.264 encode OK")
    } else {
        format!("FFmpeg {version} · VideoToolbox unavailable · software H.264 OK")
    };

    MediaEngineReport {
        healthy,
        ffmpeg_path: Some(ffmpeg.display().to_string()),
        ffprobe_path: Some(ffprobe.display().to_string()),
        ffmpeg_version: Some(version),
        ffprobe_ok,
        videotoolbox_ok: vt,
        h264_encode_ok: h264_ok,
        message,
    }
}

fn version_line(bin: &Path) -> Result<String> {
    let (code, _out, err) = run_capture(bin, &["-version".into()])?;
    if code != 0 {
        bail!("version failed");
    }
    let line = err
        .lines()
        .chain(_out.lines())
        .find(|l| l.to_ascii_lowercase().contains("ffmpeg") || l.to_ascii_lowercase().contains("ffprobe"))
        .unwrap_or("ok")
        .trim();
    // Prefer first token like "ffmpeg version 7.1.1"
    let condensed = line
        .split_whitespace()
        .take(3)
        .collect::<Vec<_>>()
        .join(" ");
    Ok(if condensed.is_empty() {
        line.to_string()
    } else {
        condensed
    })
}

fn encode_smoke(ffmpeg: &Path, videotoolbox: bool) -> Result<()> {
    let tmp = std::env::temp_dir().join(format!(
        "lemg-encode-smoke-{}-{}.mp4",
        if videotoolbox { "vt" } else { "sw" },
        Instant::now().elapsed().as_nanos()
    ));
    let _ = std::fs::remove_file(&tmp);
    let mut args = vec![
        "-y".into(),
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "color=c=black:s=320x180:d=0.2".into(),
        "-frames:v".into(),
        "3".into(),
    ];
    if videotoolbox {
        args.extend([
            "-c:v".into(),
            "h264_videotoolbox".into(),
            "-b:v".into(),
            "500k".into(),
            "-allow_sw".into(),
            "1".into(),
        ]);
    } else {
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-crf".into(),
            "30".into(),
        ]);
    }
    args.push(tmp.to_string_lossy().into_owned());
    let started = Instant::now();
    let (code, _, err) = run_capture(ffmpeg, &args)?;
    let _ = std::fs::remove_file(&tmp);
    if started.elapsed() > Duration::from_secs(30) {
        bail!("encode smoke timed out");
    }
    if code != 0 {
        bail!("encode smoke failed: {err}");
    }
    Ok(())
}

pub fn spawn_ffmpeg(bin: &Path, args: &[String]) -> Result<Child> {
    log::info!("ffmpeg {}", args.join(" "));
    let child = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    Ok(child)
}

pub fn run_capture(bin: &Path, args: &[String]) -> Result<(i32, String, String)> {
    log::info!("{} {}", bin.display(), args.join(" "));
    let output = Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((code, stdout, stderr))
}
