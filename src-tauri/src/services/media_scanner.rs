use crate::config::AppConfig;
use crate::guard::SourceGuard;
use anyhow::Result;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const SKIP_DIR_NAMES: &[&str] = &[
    ".Trash",
    ".Trashes",
    ".Spotlight-V100",
    ".fseventsd",
    ".TemporaryItems",
    "System Volume Information",
    "$RECYCLE.BIN",
];

#[derive(Debug, Clone)]
pub struct FoundMedia {
    pub path: PathBuf,
    pub relative: String,
    pub size_bytes: u64,
    pub modified: Option<String>,
    pub created: Option<String>,
}

pub fn scan_volume(guard: &SourceGuard, config: &AppConfig) -> Result<Vec<FoundMedia>> {
    let root = guard.canonicalize_root()?;
    let mut found = Vec::new();
    let walker = WalkDir::new(&root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| {
            if e.file_type().is_dir() {
                let name = e.file_name().to_string_lossy();
                !SKIP_DIR_NAMES.contains(&name.as_ref()) && !name.starts_with('.')
            } else {
                true
            }
        });

    for entry in walker {
        let entry = match entry {
            Ok(e) => e,
            Err(err) => {
                log::warn!("scan skip: {err}");
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if name.starts_with('.') || name.starts_with("._") {
            continue;
        }
        let path = entry.path();
        if !config.is_media_file(path) {
            continue;
        }
        if guard.assert_read_path(path).is_err() {
            continue;
        }
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let relative = path
            .strip_prefix(&root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        found.push(FoundMedia {
            path: path.to_path_buf(),
            relative,
            size_bytes: meta.len(),
            modified: meta.modified().ok().map(systemtime_to_rfc3339),
            created: created_time(&meta),
        });
    }
    found.sort_by(|a, b| a.relative.to_lowercase().cmp(&b.relative.to_lowercase()));
    Ok(found)
}

fn created_time(meta: &std::fs::Metadata) -> Option<String> {
    meta.created().ok().map(systemtime_to_rfc3339)
}

fn systemtime_to_rfc3339(t: std::time::SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Utc> = t.into();
    dt.to_rfc3339()
}

pub fn quick_totals(files: &[FoundMedia]) -> (u64, u64) {
    let count = files.len() as u64;
    let bytes = files.iter().map(|f| f.size_bytes).sum();
    (count, bytes)
}

pub fn is_under(root: &Path, path: &Path) -> bool {
    path.starts_with(root)
}
