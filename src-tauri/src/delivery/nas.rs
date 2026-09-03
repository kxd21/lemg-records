use crate::config::AppConfig;
use crate::pipeline::verification_engine::copy_resumable;
use crate::services::naming_engine;
use anyhow::{bail, Result};
use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NasProbe {
    pub configured: bool,
    pub available: bool,
    pub writable: bool,
    pub path: String,
    pub free_bytes: Option<u64>,
    pub message: String,
}

pub fn nas_destination(
    config: &AppConfig,
    show_name: &str,
    show_date: &str,
    session: &str,
    classification: &str,
    filename: &str,
) -> PathBuf {
    let year = naming_engine::year_from_date(show_date);
    let quarter = naming_engine::quarter_from_date(show_date);
    let folder = config.folder_for_type(classification);
    let session_token = naming_engine::normalize_token(session);
    let dir = naming_engine::delivery_folder(
        &config.nas_folder_template,
        &config.nas_root,
        &year,
        &quarter,
        show_name,
        &session_token,
        &folder,
    );
    PathBuf::from(dir).join(filename)
}

pub fn probe(nas_root: &str) -> NasProbe {
    let path = nas_root.trim().to_string();
    if path.is_empty() {
        return NasProbe {
            configured: false,
            available: false,
            writable: false,
            path,
            free_bytes: None,
            message: "NAS root is not set. Pick a mounted share below, or type a path like /Volumes/Shows.".into(),
        };
    }

    // Mount table first — never block the UI on a stalled SMB share.
    let on_mount_table = crate::services::drive_monitor::list_mounted_shares()
        .into_iter()
        .any(|m| m.path == path || path.starts_with(&(m.path + "/")));

    if !on_mount_table {
        let exists = crate::services::drive_monitor::with_timeout(Duration::from_secs(3), {
            let p = PathBuf::from(path.clone());
            move || p.exists()
        });
        match exists {
            Ok(false) | Err(_) => {
                return NasProbe {
                    configured: true,
                    available: false,
                    writable: false,
                    path,
                    free_bytes: None,
                    message: "NAS path is not mounted (or the share is not responding). Mount it in Finder first, then Test again.".into(),
                };
            }
            Ok(true) => {}
        }
    }

    let free_bytes = crate::services::drive_monitor::disk_free_bytes(Path::new(&path)).ok();

    let writable = match crate::services::drive_monitor::with_timeout(Duration::from_secs(8), {
        let p = PathBuf::from(path.clone());
        move || write_probe(&p)
    }) {
        Ok(Ok(())) => true,
        Ok(Err(_)) => false,
        Err(_) => {
            return NasProbe {
                configured: true,
                available: true,
                writable: false,
                path,
                free_bytes,
                message: "NAS is mounted but the write test timed out. The share may be overloaded — try again, or confirm Finder can create a file there.".into(),
            };
        }
    };

    let message = if !writable {
        "NAS is mounted but not writable by this Mac. Check SMB permissions.".into()
    } else if let Some(free) = free_bytes {
        format!("NAS ready. {} free.", crate::human_bytes_pub(free))
    } else {
        "NAS is mounted and writable.".into()
    };
    NasProbe {
        configured: true,
        available: true,
        writable,
        path,
        free_bytes,
        message,
    }
}

fn write_probe(root: &Path) -> Result<()> {
    let probe = root.join(".lemg-records-write-test");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&probe)?;
        use std::io::Write;
        // Do not fsync — sync_all over SMB is a common beachball cause.
        f.write_all(b"lemg-records")?;
        f.flush()?;
    }
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

pub fn copy_to_nas(
    config: &AppConfig,
    staging_file: &Path,
    dest: &Path,
    expected_sha: Option<&str>,
    source_root: &Path,
    on_progress: impl FnMut(u64, u64, f64),
) -> Result<(PathBuf, u64, bool)> {
    if config.nas_root.trim().is_empty() {
        bail!("NAS root is not configured");
    }
    let nas_root = Path::new(config.nas_root.trim());
    if !crate::services::drive_monitor::nas_available(&config.nas_root) {
        bail!("NAS unavailable — mount is missing");
    }
    let status = probe(&config.nas_root);
    if !status.writable {
        bail!("NAS is not writable");
    }

    if !source_root.as_os_str().is_empty() && source_root.exists() {
        crate::guard::assert_write_allowed(source_root, dest)?;
        crate::guard::assert_write_allowed(source_root, staging_file)?;
        if crate::guard::paths_overlap(source_root, nas_root) {
            bail!("Absolutely not. NAS root resolves onto the source volume.");
        }
    }

    if !staging_file.exists() {
        bail!("Verified staging file is missing: {}", staging_file.display());
    }

    let local_hash = match expected_sha {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => crate::pipeline::verification_engine::sha256_file(staging_file)?,
    };
    let (bytes, remote_hash, ok) =
        copy_resumable(staging_file, dest, Some(&local_hash), on_progress)?;
    let dest_hash = crate::pipeline::verification_engine::sha256_file(dest)?;
    if !dest_hash.eq_ignore_ascii_case(&local_hash) || !remote_hash.eq_ignore_ascii_case(&local_hash) {
        bail!(
            "NAS copy checksum mismatch: staging {} vs NAS {}",
            local_hash,
            dest_hash
        );
    }
    Ok((dest.to_path_buf(), bytes, ok))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn probe_detects_writable_folder() {
        let dir = std::env::temp_dir().join(format!("lemg-nas-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let p = probe(dir.to_str().unwrap());
        assert!(p.configured);
        assert!(p.available);
        assert!(p.writable);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn probe_missing_path() {
        let p = probe("/Volumes/ThisShareDoesNotExist-LEMG");
        assert!(p.configured);
        assert!(!p.available);
    }
}
