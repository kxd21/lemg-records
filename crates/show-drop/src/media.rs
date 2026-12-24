//! Optional extras that need FFmpeg: 1080p copies, spotting black cameras and
//! damaged picture. The app works without it; these are simply switched off.
use anyhow::{bail, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone)]
pub struct Ffmpeg {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

impl Ffmpeg {
    pub fn locate(extra: &[PathBuf]) -> Option<Self> {
        let mut dirs: Vec<PathBuf> = extra.to_vec();
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
        let find = |n: &str| dirs.iter().map(|d| d.join(n)).find(|p| p.is_file());
        Some(Self { ffmpeg: find("ffmpeg")?, ffprobe: find("ffprobe")? })
    }

    fn err_of(&self, args: &[&str], path: &Path, tail: &[&str]) -> Option<(bool, String)> {
        let out = Command::new(&self.ffmpeg)
            .args(["-hide_banner", "-nostdin"])
            .args(args)
            .arg("-i")
            .arg(path)
            .args(tail)
            .stdin(Stdio::null())
            .output()
            .ok()?;
        Some((out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned()))
    }

    /// Five looks spread through the file. `true` only if every one is black.
    pub fn is_black(&self, path: &Path, duration_ms: i64) -> bool {
        (1..=5).all(|i| {
            let at = format!("{:.2}", duration_ms as f64 / 1000.0 * (i as f64 / 6.0));
            self.err_of(&["-ss", &at, "-t", "2"], path, &["-an", "-vf", "blackdetect=d=0.05:pix_th=0.08:pic_th=0.99", "-f", "null", "-"])
                .is_some_and(|(ok, e)| ok && e.contains("black_start"))
        })
    }

    /// Plays short stretches near the start, middle and end.
    pub fn damage(&self, path: &Path, duration_ms: i64) -> Option<String> {
        for part in [0.02, 0.5, 0.95] {
            let secs = duration_ms as f64 / 1000.0 * part;
            let at = format!("{secs:.2}");
            let (ok, e) = self.err_of(&["-v", "error", "-ss", &at, "-t", "2"], path, &["-map", "0:v:0?", "-map", "0:a:0?", "-f", "null", "-"])?;
            if !ok || !e.trim().is_empty() {
                return Some(format!("The picture or sound is damaged around {}", clock(secs as i64)));
            }
        }
        None
    }

    pub fn duration_ms(&self, path: &Path) -> Option<i64> {
        let out = Command::new(&self.ffprobe)
            .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
            .arg(path)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().parse::<f64>().ok()?;
        Some((s * 1000.0) as i64)
    }

    /// A 1080p H.264 MP4 anyone can open. Writes only to `dest`.
    pub fn to_1080p(&self, src: &Path, dest: &Path, stop: &AtomicBool) -> Result<()> {
        let hw = cfg!(target_os = "macos");
        if hw && self.encode(src, dest, true, stop).is_ok() {
            return self.check_copy(src, dest);
        }
        self.encode(src, dest, false, stop)?;
        self.check_copy(src, dest)
    }

    fn encode(&self, src: &Path, dest: &Path, hw: bool, stop: &AtomicBool) -> Result<()> {
        let mut c = Command::new(&self.ffmpeg);
        c.args(["-y", "-hide_banner", "-nostdin", "-v", "error", "-i"]).arg(src);
        c.args(["-map", "0:v:0", "-map", "0:a:0?", "-map_metadata", "0"]);
        c.args(["-vf", "bwdif=deint=interlaced,scale='min(1920,iw)':'min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuv420p"]);
        if hw {
            c.args(["-c:v", "h264_videotoolbox", "-b:v", "12M", "-allow_sw", "1"]);
        } else {
            c.args(["-c:v", "libx264", "-preset", "faster", "-crf", "19"]);
        }
        c.args(["-c:a", "aac", "-b:a", "256k", "-ac", "2", "-movflags", "+faststart"]).arg(dest);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        loop {
            if let Some(status) = child.try_wait()? {
                if status.success() {
                    return Ok(());
                }
                bail!("the 1080p copy could not be made");
            }
            if stop.load(Ordering::SeqCst) {
                let _ = child.kill();
                let _ = child.wait();
                bail!("stopped");
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    fn check_copy(&self, src: &Path, dest: &Path) -> Result<()> {
        let p = crate::probe::probe(dest)?;
        if let Some(why) = p.problem {
            bail!("the 1080p copy came out broken: {why}");
        }
        let (want, got) = (self.duration_ms(src).unwrap_or(0), p.duration_ms.unwrap_or(0));
        if want > 0 && (want - got).abs() > 1000.max(want / 200) {
            bail!("the 1080p copy is {} long, but the recording is {}", clock(got / 1000), clock(want / 1000));
        }
        Ok(())
    }
}

pub fn clock(secs: i64) -> String {
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}
