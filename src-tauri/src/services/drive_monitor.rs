use crate::config::AppConfig;
use crate::guard;
use crate::models::DetectedVolume;
use anyhow::{bail, Result};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const SKIP_NAMES: &[&str] = &[
    "Macintosh HD",
    "Macintosh HD - Data",
    "Preboot",
    "Recovery",
    "VM",
    "Update",
    "xarts",
    "iSCPreboot",
    "Hardware",
    "Cryptexes",
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MountedShare {
    pub path: String,
    pub name: String,
    pub protocol: String,
    pub is_network: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NetworkServer {
    pub name: String,
    pub url: String,
}

struct NasCache {
    path: String,
    available: bool,
    checked_at: Instant,
}

fn nas_cache() -> &'static Mutex<Option<NasCache>> {
    static CACHE: OnceLock<Mutex<Option<NasCache>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// Run a filesystem-touching operation with a hard timeout.
/// Network volumes can block forever on exists()/df/write; never call those on the UI thread bare.
pub fn with_timeout<T: Send + 'static>(
    timeout: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.recv_timeout(timeout)
        .map_err(|_| anyhow::anyhow!("timed out after {}s waiting on a network volume", timeout.as_secs()))
}

pub fn list_volumes(config: &AppConfig) -> Result<Vec<DetectedVolume>> {
    #[cfg(target_os = "macos")]
    {
        list_macos_volumes(config)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = config;
        Ok(Vec::new())
    }
}

/// Fast mount-table listing. Does not touch hung SMB shares with exists()/readdir.
pub fn list_mounted_shares() -> Vec<MountedShare> {
    parse_mount_table()
        .into_iter()
        .filter(|m| m.path.starts_with("/Volumes/"))
        .filter(|m| {
            let name = m.name.as_str();
            !SKIP_NAMES.contains(&name) && !name.starts_with('.') && !name.contains("Time Machine")
        })
        .collect()
}

/// Bonjour browse for SMB servers on the LAN (what Finder shows under Network).
/// These are computers, not mounted shares — opening one lets Finder ask for login + share.
pub fn list_smb_servers() -> Vec<NetworkServer> {
    let mut child = match Command::new("/usr/bin/dns-sd")
        .args(["-B", "_smb._tcp", "local."])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    std::thread::sleep(Duration::from_millis(800));
    let _ = child.kill();
    let output = child.wait_with_output().ok();
    let Some(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut names = Vec::new();
    for line in text.lines() {
        // 12:10:36.993  Add        3  15 local.               _smb._tcp.           LEMG_NAS
        if !line.contains(" Add ") || !line.contains("_smb._tcp") {
            continue;
        }
        let name = line.split_whitespace().last().unwrap_or("").trim();
        if name.is_empty() || name == "Instance" || name == "Name" {
            continue;
        }
        // Skip obvious printers / self if desired — still show NAS and other hosts.
        if name.to_uppercase().contains("EPSON") || name.to_uppercase().contains("PRINTER") {
            continue;
        }
        if !names.iter().any(|n: &String| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    }
    names.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    // Prefer names containing NAS near the top.
    names.sort_by_key(|n| if n.to_uppercase().contains("NAS") { 0 } else { 1 });
    names
        .into_iter()
        .map(|name| NetworkServer {
            url: format!("smb://{name}"),
            name,
        })
        .collect()
}

fn parse_mount_table() -> Vec<MountedShare> {
    let output = Command::new("/sbin/mount")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut out = Vec::new();
    for line in text.lines() {
        // source on /Volumes/Name (smbfs, ...)
        let Some((left, right)) = line.split_once(" on ") else {
            continue;
        };
        let Some((mount_path, rest)) = right.split_once(" (") else {
            continue;
        };
        if !mount_path.starts_with("/Volumes/") {
            continue;
        }
        let name = mount_path.trim_start_matches("/Volumes/").to_string();
        let lower = rest.to_lowercase();
        let is_network = lower.contains("smbfs")
            || lower.contains("afpfs")
            || lower.contains("nfs")
            || lower.contains("webdav")
            || lower.contains("cifs");
        let protocol = if lower.contains("smbfs") || lower.contains("cifs") {
            "SMB"
        } else if lower.contains("afpfs") {
            "AFP"
        } else if lower.contains("nfs") {
            "NFS"
        } else if lower.contains("apfs") {
            "APFS"
        } else if lower.contains("hfs") {
            "HFS"
        } else {
            "Volume"
        };
        let _ = left;
        out.push(MountedShare {
            path: mount_path.to_string(),
            name,
            protocol: protocol.into(),
            is_network,
        });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

#[cfg(target_os = "macos")]
fn list_macos_volumes(config: &AppConfig) -> Result<Vec<DetectedVolume>> {
    let mut volumes = Vec::new();
    let nas = configured_nas_root(config);
    for share in list_mounted_shares() {
        if let Some(nas) = &nas {
            if guard::paths_overlap(Path::new(&share.path), nas) {
                continue;
            }
        }
        // Network mounts are NAS destinations, never recording sources.
        if share.is_network {
            continue;
        }
        match with_timeout(Duration::from_secs(3), {
            let path = PathBuf::from(share.path.clone());
            let name = share.name.clone();
            move || inspect_volume(&path, &name)
        }) {
            Ok(Ok(v)) => {
                if v.mount_path != "/" {
                    volumes.push(v);
                }
            }
            Ok(Err(e)) => log::warn!("skip volume {}: {e}", share.path),
            Err(e) => log::warn!("skip volume {}: {e}", share.path),
        }
    }
    volumes.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(volumes)
}

fn configured_nas_root(config: &AppConfig) -> Option<PathBuf> {
    if config.nas_root.trim().is_empty() {
        None
    } else {
        Some(PathBuf::from(&config.nas_root))
    }
}

fn inspect_volume(path: &Path, name: &str) -> Result<DetectedVolume> {
    let info = diskutil_info(path)?;
    Ok(DetectedVolume {
        mount_path: path.to_string_lossy().into_owned(),
        name: info.volume_name.unwrap_or_else(|| name.to_string()),
        media_name: info.media_name,
        volume_uuid: info.volume_uuid,
        serial: info.serial,
        protocol: info.protocol.clone(),
        capacity_bytes: info.total_bytes,
        used_bytes: info.total_bytes.saturating_sub(info.free_bytes),
        free_bytes: info.free_bytes,
        is_internal: info.internal,
        is_network: info
            .protocol
            .as_deref()
            .map(|p| {
                p.eq_ignore_ascii_case("SMB")
                    || p.eq_ignore_ascii_case("AFP")
                    || p.eq_ignore_ascii_case("NFS")
            })
            .unwrap_or(false),
        media_file_count: 0,
        media_bytes: 0,
        duration_ms: 0,
        duplicate: None,
        sessions: Vec::new(),
    })
}

struct DiskInfo {
    volume_name: Option<String>,
    volume_uuid: Option<String>,
    media_name: Option<String>,
    serial: Option<String>,
    protocol: Option<String>,
    total_bytes: u64,
    free_bytes: u64,
    internal: bool,
}

fn diskutil_info(path: &Path) -> Result<DiskInfo> {
    let output = Command::new("/usr/sbin/diskutil")
        .args(["info", &path.to_string_lossy()])
        .output()?;
    if !output.status.success() {
        bail!("diskutil failed for {}", path.display());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(parse_diskutil(&text))
}

fn parse_diskutil(text: &str) -> DiskInfo {
    DiskInfo {
        volume_name: kv(text, "Volume Name"),
        volume_uuid: kv(text, "Volume UUID"),
        media_name: kv(text, "Media Name").or_else(|| kv(text, "Disk / Partition / Map")),
        serial: kv(text, "Disk / Partition UUID").or_else(|| kv(text, "Volume UUID")),
        protocol: kv(text, "Protocol"),
        total_bytes: bytes_field(text, "Disk Size")
            .or_else(|| bytes_field(text, "Total Size"))
            .unwrap_or(0),
        free_bytes: bytes_field(text, "Volume Free Space").unwrap_or(0),
        internal: kv(text, "Internal")
            .map(|v| v.eq_ignore_ascii_case("Yes"))
            .unwrap_or(false),
    }
}

fn kv(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix(key) {
            if let Some(val) = rest.trim().strip_prefix(':') {
                let val = val.trim();
                if val.is_empty() || val == "Not applicable" || val == "None" {
                    return None;
                }
                return Some(val.to_string());
            }
        }
    }
    None
}

fn bytes_field(text: &str, key: &str) -> Option<u64> {
    let val = kv(text, key)?;
    let re = Regex::new(r"\((\d+)\s+Bytes\)").ok()?;
    re.captures(&val)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

pub fn disk_free_bytes(path: &Path) -> Result<u64> {
    let path = path.to_path_buf();
    match with_timeout(Duration::from_secs(5), move || disk_free_bytes_inner(&path)) {
        Ok(inner) => inner,
        Err(e) => Err(e),
    }
}

fn disk_free_bytes_inner(path: &Path) -> Result<u64> {
    let output = Command::new("/bin/df")
        .args(["-k", &path.to_string_lossy()])
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().nth(1).unwrap_or("");
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() >= 4 {
        let avail_kb: u64 = cols[3].parse().unwrap_or(0);
        return Ok(avail_kb.saturating_mul(1024));
    }
    Ok(0)
}

pub fn path_available(path: &Path) -> bool {
    let path = path.to_path_buf();
    with_timeout(Duration::from_secs(2), move || path.exists()).unwrap_or(false)
}

pub fn nas_available(nas_root: &str) -> bool {
    if nas_root.trim().is_empty() {
        return false;
    }
    let path = nas_root.trim().to_string();
    // Prefer mount-table membership — no syscall into a stalled SMB tree.
    if list_mounted_shares().iter().any(|m| {
        m.path == path
            || path.starts_with(&(m.path.clone() + "/"))
            || m.path.starts_with(&(path.clone() + "/"))
    }) {
        if let Ok(mut cache) = nas_cache().lock() {
            *cache = Some(NasCache {
                path: path.clone(),
                available: true,
                checked_at: Instant::now(),
            });
        }
        return true;
    }
    if let Ok(guard) = nas_cache().lock() {
        if let Some(c) = guard.as_ref() {
            if c.path == path && c.checked_at.elapsed() < Duration::from_secs(15) {
                return c.available;
            }
        }
    }
    let available = with_timeout(Duration::from_secs(2), {
        let p = PathBuf::from(path.clone());
        move || p.is_dir()
    })
    .unwrap_or(false);
    if let Ok(mut guard) = nas_cache().lock() {
        *guard = Some(NasCache {
            path,
            available,
            checked_at: Instant::now(),
        });
    }
    available
}

/// Try to auto-mount the configured NAS share if it looks like an SMB/AFP/NFS URL
/// or a `/Volumes/…` path that isn't currently mounted.
///
/// On macOS this calls `open smb://…` which makes Finder mount the share using
/// cached Keychain credentials (no password prompt if the Mac remembers it).
/// Returns `true` if the share became available after the attempt.
pub fn auto_mount_nas(config: &AppConfig) -> bool {
    let nas = config.nas_root.trim().to_string();
    if nas.is_empty() {
        return false;
    }
    // Already mounted? Nothing to do.
    if nas_available(&nas) {
        return true;
    }
    // If the configured root looks like a network URL we can ask Finder to mount it.
    let lower = nas.to_lowercase();
    let url = if lower.starts_with("smb://") || lower.starts_with("afp://") || lower.starts_with("nfs://") {
        Some(nas.clone())
    } else if nas.starts_with("/Volumes/") {
        // Try to derive a share name from the path and mount via smb://
        // e.g. /Volumes/Shows → we look in the mount table for the parent share.
        // If the parent share is already up this branch is unreachable (nas_available was true).
        // We cannot guess the server URL from a bare path, so skip.
        None
    } else {
        None
    };
    if let Some(url) = url {
        log::info!("NAS auto-mount: attempting {url}");
        let status = std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        match status {
            Ok(s) if s.success() => {
                // Give Finder a few seconds to authenticate + mount.
                for _ in 0..6 {
                    std::thread::sleep(Duration::from_secs(1));
                    if nas_available(&nas) {
                        log::info!("NAS auto-mount: {nas} is now available");
                        return true;
                    }
                }
                log::warn!("NAS auto-mount: {url} opened but share not yet visible at {nas}");
            }
            Ok(s) => log::warn!("NAS auto-mount: open exited with {s}"),
            Err(e) => log::warn!("NAS auto-mount: failed to run open: {e}"),
        }
    }
    // For /Volumes paths we can't auto-mount, but the share may appear later
    // when the user opens Finder. Just report the current state.
    nas_available(&nas)
}

/// Locate a remounted SSD by Volume UUID (stable across /Volumes name changes).
pub fn find_mount_by_uuid(config: &AppConfig, uuid: &str) -> Option<String> {
    let uuid = uuid.trim();
    if uuid.is_empty() {
        return None;
    }
    let Ok(volumes) = list_volumes(config) else {
        return None;
    };
    volumes
        .into_iter()
        .find(|v| {
            v.volume_uuid
                .as_deref()
                .map(|u| u.eq_ignore_ascii_case(uuid))
                .unwrap_or(false)
        })
        .map(|v| v.mount_path)
}
