//! Look through whatever was dropped. Read-only, start to finish.
use crate::media::Ffmpeg;
use crate::probe::{self, Probe};
use anyhow::{bail, Result};
use chrono::{DateTime, Local, NaiveDateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const VIDEO: &[&str] = &["mp4", "mov", "m4v", "mxf", "mkv", "avi", "mts", "m2ts", "braw"];
pub const AUDIO: &[&str] = &["wav", "mp3", "aif", "aiff", "m4a", "flac", "bwf"];
const SKIP_DIRS: &[&str] = &["System Volume Information", "$RECYCLE.BIN", "lost+found"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Video,
    Audio,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FoundFile {
    pub id: String,
    pub path: PathBuf,
    /// Folders between the dropped item and the file, dropped item first.
    pub folders: Vec<String>,
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub probe: Probe,
    /// When recording started, in this Mac's time.
    pub start: Option<NaiveDateTime>,
    pub start_from: Option<String>,
    /// Id of an identical file, compared byte for byte.
    pub same_as: Option<String>,
    pub black: bool,
}

impl FoundFile {
    pub fn stem(&self) -> &str {
        self.name.rsplit_once('.').map(|(a, _)| a).unwrap_or(&self.name)
    }

    pub fn shown(&self) -> String {
        let mut p = self.folders.clone();
        p.push(self.name.clone());
        p.join("/")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scan {
    pub dropped: Vec<PathBuf>,
    pub files: Vec<FoundFile>,
    /// Folders macOS would not let the app read.
    pub unreadable: Vec<String>,
    pub had_ffmpeg: bool,
}

pub struct Progress<'a> {
    pub on: &'a mut dyn FnMut(&str, usize, usize),
    pub stop: &'a std::sync::atomic::AtomicBool,
}

impl Progress<'_> {
    fn tick(&mut self, what: &str, done: usize, total: usize) -> Result<()> {
        if self.stop.load(std::sync::atomic::Ordering::SeqCst) {
            bail!("stopped");
        }
        (self.on)(what, done, total);
        Ok(())
    }
}

pub fn scan(dropped: &[PathBuf], ffmpeg: Option<&Ffmpeg>, progress: &mut Progress) -> Result<Scan> {
    let mut out = Scan { dropped: dropped.to_vec(), had_ffmpeg: ffmpeg.is_some(), ..Default::default() };
    let mut seen = std::collections::BTreeSet::new();
    for root in dropped {
        if !root.exists() {
            bail!("I can't find {}. Is the drive still plugged in?", root.display());
        }
        let label = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let walker = walkdir::WalkDir::new(root).follow_links(false).sort_by_file_name().into_iter().filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            e.depth() == 0 || !(n.starts_with('.') || SKIP_DIRS.contains(&n.as_ref()))
        });
        for entry in walker {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    out.unreadable.push(e.path().unwrap_or(root).display().to_string());
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path().to_path_buf();
            // Dropping a folder and something inside it must not count twice.
            if !seen.insert(path.clone()) {
                continue;
            }
            progress.tick("Finding recordings", out.files.len(), 0)?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            let mut folders: Vec<String> = Vec::new();
            if rel.as_os_str().is_empty() {
                // A single file was dropped.
            } else {
                folders.push(label.clone());
                folders.extend(rel.parent().into_iter().flat_map(|p| p.components()).map(|c| c.as_os_str().to_string_lossy().into_owned()));
            }
            let e = probe::ext(&path);
            let kind = if VIDEO.contains(&e.as_str()) {
                Kind::Video
            } else if AUDIO.contains(&e.as_str()) {
                Kind::Audio
            } else {
                Kind::Other
            };
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(_) => {
                    out.unreadable.push(path.display().to_string());
                    continue;
                }
            };
            out.files.push(FoundFile {
                id: hex::encode(&Sha256::digest(path.to_string_lossy().as_bytes())[..6]),
                name: entry.file_name().to_string_lossy().into_owned(),
                path,
                folders,
                kind,
                size: meta.len(),
                modified: meta.modified().ok().map(Into::into),
                probe: Probe::default(),
                start: None,
                start_from: None,
                same_as: None,
                black: false,
            });
        }
    }

    let total = out.files.iter().filter(|f| f.kind != Kind::Other).count();
    let mut done = 0;
    for f in out.files.iter_mut().filter(|f| f.kind != Kind::Other) {
        progress.tick("Checking recordings", done, total)?;
        done += 1;
        f.probe = match probe::probe(&f.path) {
            Ok(p) => p,
            Err(e) => Probe { problem: Some(format!("The drive couldn't read this file ({e})")), ..Default::default() },
        };
        if let (Some(ff), None) = (ffmpeg, &f.probe.problem) {
            if f.probe.duration_ms.is_none() {
                f.probe.duration_ms = ff.duration_ms(&f.path);
            }
            let ms = f.probe.duration_ms.unwrap_or(0);
            if ms > 0 {
                f.probe.problem = ff.damage(&f.path, ms);
            }
            if f.probe.problem.is_none() && f.kind == Kind::Video && ms > 0 {
                f.black = ff.is_black(&f.path, ms);
            }
        }
        let (start, from) = start_time(f.probe.created, f.modified, f.probe.duration_ms, &|t| t.with_timezone(&Local).naive_local());
        f.start = start;
        f.start_from = from.map(str::to_string);
    }
    find_duplicates(&mut out.files, progress)?;
    Ok(out)
}

/// Recorders disagree about whether they stamp world time or wall-clock time.
/// The file is saved when recording stops, so start + length should land on
/// the saved time; whichever reading does is the right one.
pub fn start_time(
    created: Option<DateTime<Utc>>,
    modified: Option<DateTime<Utc>>,
    duration_ms: Option<i64>,
    local: &dyn Fn(DateTime<Utc>) -> NaiveDateTime,
) -> (Option<NaiveDateTime>, Option<&'static str>) {
    let len = chrono::Duration::milliseconds(duration_ms.unwrap_or(0));
    if let Some(c) = created {
        if let Some(m) = modified {
            let saved = local(m);
            let off = |start: NaiveDateTime| {
                let whole = (start + len - saved).num_seconds().abs();
                whole.min((start - saved).num_seconds().abs())
            };
            if off(local(c)) > 1800 && off(c.naive_utc()) <= 600 {
                return (Some(c.naive_utc()), Some("the recorder's clock"));
            }
        }
        return (Some(local(c)), Some("the recorder's clock"));
    }
    match (modified, duration_ms) {
        (Some(m), Some(_)) => (Some(local(m) - len), Some("the time the file was saved")),
        _ => (None, None),
    }
}

fn sample(path: &Path, size: u64) -> std::io::Result<[u8; 32]> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    for i in 0..8u64 {
        let at = size.saturating_sub(buf.len() as u64) / 7 * i;
        f.seek(SeekFrom::Start(at))?;
        let n = f.read(&mut buf)?;
        h.update(&buf[..n]);
    }
    Ok(h.finalize().into())
}

fn identical(a: &Path, b: &Path, progress: &mut Progress) -> Result<bool> {
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    let (mut ba, mut bb) = (vec![0u8; 4 << 20], vec![0u8; 4 << 20]);
    loop {
        progress.tick("Comparing look-alike files", 0, 0)?;
        let n = fa.read(&mut ba)?;
        if n == 0 {
            return Ok(fb.read(&mut bb)? == 0);
        }
        if fb.read_exact(&mut bb[..n]).is_err() || ba[..n] != bb[..n] {
            return Ok(false);
        }
    }
}

fn find_duplicates(files: &mut [FoundFile], progress: &mut Progress) -> Result<()> {
    let mut by_size: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        if f.kind != Kind::Other && f.size > 0 {
            by_size.entry(f.size).or_default().push(i);
        }
    }
    for group in by_size.values().filter(|g| g.len() > 1) {
        let mut kept: Vec<(usize, Option<[u8; 32]>)> = Vec::new();
        for &i in group {
            let s = sample(&files[i].path, files[i].size).ok();
            let mut twin = None;
            for (k, ks) in &kept {
                if s.is_some() && *ks == s && identical(&files[*k].path, &files[i].path, progress)? {
                    twin = Some(files[*k].id.clone());
                    break;
                }
            }
            match twin {
                Some(id) => files[i].same_as = Some(id),
                None => kept.push((i, s)),
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    #[test]
    fn works_out_which_clock_the_recorder_used() {
        // Eastern in winter.
        let est = |t: DateTime<Utc>| t.naive_utc() - Duration::hours(5);
        let hour = Some(3_600_000);
        let real_start = Utc.with_ymd_and_hms(2026, 11, 19, 14, 0, 0).unwrap(); // 9 AM
        let saved = Some(real_start + Duration::hours(1));
        let nine = est(real_start);
        // Stamped in world time.
        assert_eq!(start_time(Some(real_start), saved, hour, &est).0, Some(nine));
        // Stamped with the wall clock but labelled as world time.
        let wall = Utc.with_ymd_and_hms(2026, 11, 19, 9, 0, 0).unwrap();
        assert_eq!(start_time(Some(wall), saved, hour, &est).0, Some(nine));
        // No stamp: saved time minus length.
        assert_eq!(start_time(None, saved, hour, &est).0, Some(nine));
        // Copied later: nothing agrees, so trust the stamp as written.
        let late = Some(real_start + Duration::days(9));
        assert_eq!(start_time(Some(real_start), late, hour, &est).0, Some(nine));
        assert_eq!(start_time(None, None, hour, &est).0, None);
    }
}
