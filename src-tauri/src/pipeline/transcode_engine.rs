use crate::config::AppConfig;
use crate::guard::SourceGuard;
use crate::state::JobControl;
use anyhow::{bail, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct TranscodeResult {
    pub output_path: PathBuf,
    pub used_hardware: bool,
}

pub fn transcode_file(
    ffmpeg: &Path,
    guard: &SourceGuard,
    source: &Path,
    dest_final: &Path,
    config: &AppConfig,
    has_audio: bool,
    audio_channels: Option<i64>,
    interlaced: bool,
    control: &JobControl,
    recording_id: i64,
    duration_ms: Option<i64>,
    mut on_progress: impl FnMut(f64, Option<f64>, Option<i64>),
) -> Result<TranscodeResult> {
    guard.assert_read_path(source)?;
    guard.assert_not_write_target(dest_final)?;
    if let Some(parent) = dest_final.parent() {
        std::fs::create_dir_all(parent)?;
        guard.assert_not_write_target(&parent.join("x"))?;
    }

    let partial = dest_final.with_extension("partial.mp4");
    guard.assert_not_write_target(&partial)?;
    let _ = std::fs::remove_file(&partial);

    let mut used_hw = config.encoding.hwaccel;
    let args = build_args(source, &partial, config, has_audio, audio_channels, interlaced, used_hw);
    match run_ffmpeg(ffmpeg, &args, control, recording_id, duration_ms, &mut on_progress) {
        Ok(()) => {}
        Err(e) if used_hw => {
            log::warn!("hardware encode failed ({e}); retrying software");
            let _ = std::fs::remove_file(&partial);
            used_hw = false;
            let args = build_args(source, &partial, config, has_audio, audio_channels, interlaced, false);
            run_ffmpeg(ffmpeg, &args, control, recording_id, duration_ms, &mut on_progress)?;
        }
        Err(e) => return Err(e),
    }

    if !partial.exists() || std::fs::metadata(&partial)?.len() == 0 {
        bail!("transcode produced an empty file");
    }
    if dest_final.exists() {
        std::fs::remove_file(dest_final)?;
    }
    // ffmpeg exit 0 is not verification. Leave the .partial in place until
    // CONTAINER/STRUCTURE/DECODE/INTEGRITY succeed, then the verify stage renames it.
    Ok(TranscodeResult {
        output_path: partial,
        used_hardware: used_hw,
    })
}

fn build_args(
    source: &Path,
    dest: &Path,
    config: &AppConfig,
    has_audio: bool,
    audio_channels: Option<i64>,
    interlaced: bool,
    hw: bool,
) -> Vec<String> {
    let w = config.encoding.width;
    let h = config.encoding.height;
    let deint = if interlaced { "yadif=0:-1:0," } else { "" };
    let vf = if config.encoding.pad {
        format!(
            "{deint}scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:black,format=yuv420p"
        )
    } else {
        format!("{deint}scale=-2:{h}:flags=lanczos,format=yuv420p")
    };
    let mut args = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-nostdin".into(),
        // Thread-based decoding for multi-core utilization
        "-threads".into(),
        "0".into(),
    ];

    // Hardware-accelerated decoding on macOS when using VT encoder
    if hw {
        args.extend(["-hwaccel".into(), "videotoolbox".into()]);
    }

    args.extend([
        "-i".into(),
        source.to_string_lossy().into_owned(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
        "-map".into(),
        "0:v:0".into(),
        "-vf".into(),
        vf,
    ]);
    if hw {
        args.extend([
            "-c:v".into(),
            "h264_videotoolbox".into(),
            "-b:v".into(),
            config.encoding.video_bitrate.clone(),
            // Realtime priority — maximise throughput on Apple Silicon
            "-realtime".into(),
            "0".into(),
            "-allow_sw".into(),
            "1".into(),
            // Profile and level for wide compatibility
            "-profile:v".into(),
            "high".into(),
            "-level".into(),
            "4.1".into(),
        ]);
    } else {
        let num_cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        // Use faster preset on machines with fewer cores, medium otherwise
        let preset = if num_cpus >= 8 { "medium" } else { "faster" };
        args.extend([
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            preset.into(),
            "-crf".into(),
            config.encoding.crf.to_string(),
            "-profile:v".into(),
            "high".into(),
            "-level".into(),
            "4.1".into(),
            // x264 threading: let it auto-detect
            "-x264-params".into(),
            format!("threads={num_cpus}:lookahead_threads=2"),
        ]);
    }
    if has_audio {
        let preserve = config.encoding.audio_mode.eq_ignore_ascii_case("preserve");
        let ac = if preserve {
            audio_channels.unwrap_or(2).clamp(1, 16).to_string()
        } else {
            "2".into()
        };
        args.extend([
            "-map".into(),
            "0:a:0?".into(),
            "-c:a".into(),
            "aac".into(),
            "-ar".into(),
            config.encoding.audio_hz.to_string(),
            "-ac".into(),
            ac,
            "-b:a".into(),
            if preserve && audio_channels.unwrap_or(2) > 2 {
                "512k".into()
            } else {
                "256k".into()
            },
        ]);
    } else {
        args.push("-an".into());
    }
    args.extend(["-movflags".into(), "+faststart".into()]);
    args.push(dest.to_string_lossy().into_owned());
    args
}

fn run_ffmpeg(
    ffmpeg: &Path,
    args: &[String],
    control: &JobControl,
    recording_id: i64,
    duration_ms: Option<i64>,
    on_progress: &mut impl FnMut(f64, Option<f64>, Option<i64>),
) -> Result<()> {
    let mut child = crate::services::ffmpeg::spawn_ffmpeg(ffmpeg, args)?;
    *control.kill_ffmpeg_pid.lock() = child.id().into();
    let stdout = child.stdout.take().unwrap();
    let reader = BufReader::new(stdout);
    let started = Instant::now();
    let mut last_out_ms: i64 = 0;
    // Throttle progress callbacks to avoid flooding the UI and DB (~4 Hz)
    let mut last_report = Instant::now();
    let report_interval = Duration::from_millis(250);

    for line in reader.lines() {
        if control.is_cancelled(recording_id) || control.is_paused() {
            let _ = child.kill();
            let _ = child.wait();
            *control.kill_ffmpeg_pid.lock() = None;
            if control.is_cancelled(recording_id) {
                bail!("cancelled");
            }
            bail!("paused");
        }
        let Ok(line) = line else { continue };
        if let Some(v) = line.strip_prefix("out_time_ms=") {
            if let Ok(us) = v.parse::<i64>() {
                // FFmpeg -progress out_time_ms is microseconds
                let done_ms = us / 1000;
                last_out_ms = done_ms;
                if let Some(total) = duration_ms.filter(|d| *d > 0) {
                    let now = Instant::now();
                    if now.duration_since(last_report) >= report_interval {
                        last_report = now;
                        let pct = ((done_ms as f64 / total as f64) * 100.0).clamp(0.0, 99.5);
                        let elapsed = started.elapsed().as_secs_f64().max(0.001);
                        let rate = (done_ms as f64 / 1000.0) / elapsed;
                        let remain = if rate > 0.0 {
                            Some((((total - done_ms).max(0) as f64) / 1000.0 / rate) as i64)
                        } else {
                            None
                        };
                        on_progress(pct, Some(rate), remain);
                    }
                }
            }
        } else if line == "progress=end" {
            break;
        }
    }
    let status = child.wait()?;
    *control.kill_ffmpeg_pid.lock() = None;
    if !status.success() {
        bail!("ffmpeg exited with {status}");
    }
    let _ = last_out_ms;
    on_progress(100.0, None, Some(0));
    Ok(())
}

pub fn extract_preview_jpegs(
    ffmpeg: &Path,
    guard: &SourceGuard,
    source: &Path,
    dest_dir: &Path,
    duration_ms: Option<i64>,
) -> Result<Vec<(i64, PathBuf)>> {
    guard.assert_read_path(source)?;
    guard.assert_not_write_target(dest_dir)?;
    std::fs::create_dir_all(dest_dir)?;
    let times = sample_times(duration_ms);
    let mut frames = Vec::new();
    for (i, ts) in times.iter().enumerate() {
        let dest = dest_dir.join(format!("frame_{i:02}.jpg"));
        let ss = format!("{:.3}", *ts as f64 / 1000.0);
        let args = vec![
            "-y".into(),
            "-ss".into(),
            ss,
            "-i".into(),
            source.to_string_lossy().into_owned(),
            "-frames:v".into(),
            "1".into(),
            "-q:v".into(),
            "4".into(),
            dest.to_string_lossy().into_owned(),
        ];
        let (code, _, stderr) = crate::services::ffmpeg::run_capture(ffmpeg, &args)?;
        if code == 0 && dest.exists() {
            frames.push((*ts, dest));
        } else {
            log::warn!("preview frame failed at {ts}ms: {stderr}");
        }
    }
    Ok(frames)
}

/// One still from a verified final export, used for NAS/Dropbox Preview folders.
pub fn extract_export_preview(ffmpeg: &Path, video: &Path, dest: &Path) -> Result<PathBuf> {
    if dest.exists() && dest.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(dest.to_path_buf());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let args = vec![
        "-y".into(),
        "-ss".into(),
        "5".into(),
        "-i".into(),
        video.to_string_lossy().into_owned(),
        "-frames:v".into(),
        "1".into(),
        "-q:v".into(),
        "3".into(),
        dest.to_string_lossy().into_owned(),
    ];
    let (code, _, stderr) = crate::services::ffmpeg::run_capture(ffmpeg, &args)?;
    if code != 0 || !dest.exists() {
        anyhow::bail!("export preview failed: {stderr}");
    }
    Ok(dest.to_path_buf())
}

fn sample_times(duration_ms: Option<i64>) -> Vec<i64> {
    let dur = duration_ms.unwrap_or(0).max(0);
    if dur < 30_000 {
        let pts = [0.05, 0.15, 0.35, 0.55, 0.75];
        return pts
            .into_iter()
            .map(|p| ((dur as f64) * p) as i64)
            .collect();
    }
    let mut t = vec![30_000, 60_000, 120_000, 180_000, 300_000];
    t.retain(|x| *x < dur.saturating_sub(500));
    if t.is_empty() {
        t.push(dur / 2);
    }
    t
}
