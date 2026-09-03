use anyhow::{bail, Result};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

/// Enforces that a recording SSD is read-only from this application's perspective.
///
/// Every application-generated write — FFmpeg output, `.partial` files, thumbnails,
/// proxies, manifests, logs, SQLite, NAS destinations — must pass `assert_not_write_target`.
/// Paths are canonicalized (symlinks resolved) and compared case-insensitively so
/// `/Volumes/Shows` and `/Volumes/SHOWS` cannot be mistaken for different volumes.
#[derive(Debug, Clone)]
pub struct SourceGuard {
    volume_root: PathBuf,
    canonical_root: PathBuf,
}

impl SourceGuard {
    pub fn new(volume_root: impl Into<PathBuf>) -> Result<Self> {
        let volume_root = volume_root.into();
        if !volume_root.exists() {
            bail!("source volume is not mounted: {}", volume_root.display());
        }
        let canonical_root = resolve_existing(&volume_root)?;
        Ok(Self {
            volume_root,
            canonical_root,
        })
    }

    pub fn root(&self) -> &Path {
        &self.volume_root
    }

    pub fn canonicalize_root(&self) -> Result<PathBuf> {
        Ok(self.canonical_root.clone())
    }

    /// Resolve a path that must remain on the source volume. Follows symlinks
    /// and rejects anything that escapes the volume root.
    pub fn assert_read_path(&self, path: &Path) -> Result<PathBuf> {
        if !path.exists() {
            bail!("source path does not exist: {}", path.display());
        }
        let canon = resolve_existing(path)?;
        if !is_within(&self.canonical_root, &canon) {
            bail!(
                "refusing path outside source volume: {} (root {})",
                canon.display(),
                self.canonical_root.display()
            );
        }
        Ok(canon)
    }

    pub fn can_write(&self, output: &Path) -> bool {
        self.assert_not_write_target(output).is_ok()
    }

    /// Deny any write whose resolved destination lives on the source volume.
    /// This is the only write gate. Callers must not "promise" to avoid the SSD.
    pub fn assert_not_write_target(&self, output: &Path) -> Result<()> {
        assert_write_allowed(&self.canonical_root, output)
    }

    pub fn open_read(&self, path: &Path) -> Result<File> {
        let path = self.assert_read_path(path)?;
        Ok(OpenOptions::new().read(true).write(false).open(path)?)
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.assert_read_path(path).is_ok()
    }
}

/// Reject `dest` if it resolves inside `source_root`. Used for NAS / staging checks
/// even when a `SourceGuard` is not already in hand.
pub fn assert_write_allowed(source_root: &Path, dest: &Path) -> Result<()> {
    let root = if source_root.exists() {
        resolve_existing(source_root)?
    } else {
        bail!(
            "source volume is not mounted: {}",
            source_root.display()
        );
    };
    let candidate = resolve_write_target(dest)?;
    if is_within(&root, &candidate) || path_stems_match(&root, &candidate) {
        bail!(
            "Absolutely not. Refusing to write onto the source volume ({}). Destination resolved to {}.",
            root.display(),
            candidate.display()
        );
    }
    Ok(())
}

pub fn paths_overlap(a: &Path, b: &Path) -> bool {
    let ac = resolve_write_target(a).unwrap_or_else(|_| a.to_path_buf());
    let bc = resolve_write_target(b).unwrap_or_else(|_| b.to_path_buf());
    is_within(&ac, &bc) || is_within(&bc, &ac) || same_volume_identity(&ac, &bc) && path_stems_match(&ac, &bc)
}

fn resolve_existing(path: &Path) -> Result<PathBuf> {
    Ok(path.canonicalize()?)
}

/// Canonicalize a write destination even if the file does not exist yet:
/// walk up to an existing ancestor, resolve it, then rejoin the remainder.
fn resolve_write_target(path: &Path) -> Result<PathBuf> {
    if path.exists() {
        return resolve_existing(path);
    }
    let mut remainder = Vec::new();
    let mut cursor = path.to_path_buf();
    loop {
        if cursor.exists() {
            let mut resolved = resolve_existing(&cursor)?;
            for part in remainder.iter().rev() {
                resolved.push(part);
            }
            return Ok(resolved);
        }
        match cursor.file_name() {
            Some(name) => remainder.push(name.to_os_string()),
            None => break,
        }
        if !cursor.pop() {
            break;
        }
    }
    Ok(path.to_path_buf())
}

fn is_within(root: &Path, candidate: &Path) -> bool {
    if candidate == root {
        return true;
    }
    candidate.starts_with(root) || is_within_caseless(root, candidate)
}

fn is_within_caseless(root: &Path, candidate: &Path) -> bool {
    let root_s = normalize_cmp(root);
    let cand_s = normalize_cmp(candidate);
    cand_s == root_s || cand_s.starts_with(&(root_s.clone() + "/")) || cand_s.starts_with(&(root_s + "\\"))
}

fn normalize_cmp(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

fn path_stems_match(a: &Path, b: &Path) -> bool {
    normalize_cmp(a) == normalize_cmp(b)
}

fn same_volume_identity(a: &Path, b: &Path) -> bool {
    volume_dev(a)
        .zip(volume_dev(b))
        .map(|(da, db)| da == db)
        .unwrap_or(false)
}

#[cfg(unix)]
fn volume_dev(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    let probe = if path.exists() {
        path.to_path_buf()
    } else {
        path.parent()
            .filter(|p| p.exists())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    };
    std::fs::metadata(probe).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn volume_dev(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("lemg-guard-{}-{}", std::process::id(), name));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rejects_write_on_source() {
        let dir = scratch("src");
        let guard = SourceGuard::new(&dir).unwrap();
        let out = dir.join("clip.mp4");
        assert!(guard.assert_not_write_target(&out).is_err());
        assert!(!guard.can_write(&out));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_partial_and_nested_writes() {
        let dir = scratch("nested");
        let guard = SourceGuard::new(&dir).unwrap();
        assert!(guard.assert_not_write_target(&dir.join("a/b/clip.partial.mp4")).is_err());
        assert!(guard.assert_not_write_target(&dir.join("Manifest/show.json")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn allows_write_off_source() {
        let src = scratch("allow-src");
        let dest_root = scratch("allow-dest");
        let guard = SourceGuard::new(&src).unwrap();
        guard
            .assert_not_write_target(&dest_root.join("staging/out.mp4"))
            .unwrap();
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&dest_root);
    }

    #[test]
    fn canonicalize_follows_symlink_into_source() {
        let src = scratch("link-src");
        let outside = scratch("link-out");
        fs::write(src.join("secret.mov"), b"x").unwrap();
        let link = outside.join("alias");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&src, &link).unwrap();
            let guard = SourceGuard::new(&src).unwrap();
            assert!(guard.assert_not_write_target(&link.join("oops.mp4")).is_err());
        }
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn caseless_collision_is_the_same_volume() {
        let src = scratch("CaseRoot");
        let guard = SourceGuard::new(&src).unwrap();
        let sneaky = PathBuf::from(src.to_string_lossy().to_uppercase()).join("out.mp4");
        // On a case-insensitive FS this is the source; on a sensitive FS the path may not exist
        // as a different directory, but caseless prefix still matches the same string family.
        if sneaky.parent().map(|p| p.exists()).unwrap_or(false) || normalize_cmp(&src) == normalize_cmp(sneaky.parent().unwrap_or(&src)) {
            assert!(guard.assert_not_write_target(&sneaky).is_err());
        }
        let _ = fs::remove_dir_all(&src);
    }
}
