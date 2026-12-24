//! Dropbox for the older NAS and 1080p flow. The connection, retries and
//! fingerprint checks are the ones the show flow uses (`show_drop::dropbox`).
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use show_drop::dropbox::{correct_offset, Client, Endpoints, Error};
use show_drop::hash::hash_file;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const KEYRING_SERVICE: &str = if cfg!(test) { "com.lemg.records.test" } else { "com.lemg.records" };
const KEYRING_USER: &str = "dropbox-refresh";
/// Dropbox wants pieces in multiples of 4 MB.
const CHUNK: usize = 8 * 1024 * 1024;

/// The Dropbox sign-in, in this Mac's Keychain.
pub struct Keychain;

impl Keychain {
    fn entry() -> Result<keyring::Entry> {
        Ok(keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)?)
    }
}

impl show_drop::desk::Vault for Keychain {
    fn get(&self) -> Option<String> {
        Self::entry().ok()?.get_password().ok().filter(|s| !s.is_empty())
    }
    fn set(&self, token: &str) -> Result<()> {
        Ok(Self::entry()?.set_password(token)?)
    }
    fn clear(&self) {
        if let Ok(e) = Self::entry() {
            let _ = e.delete_credential();
        }
    }
}

fn load_refresh() -> Option<String> {
    show_drop::desk::Vault::get(&Keychain)
}

pub fn is_connected() -> bool {
    load_refresh().is_some()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadCheckpoint {
    pub session_id: String,
    pub offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteMeta {
    pub path: String,
    pub size: u64,
    pub content_hash: Option<String>,
}

pub fn dropbox_path(
    template: &str,
    show_name: &str,
    show_date: &str,
    session: &str,
    type_folder: &str,
    filename: &str,
) -> String {
    let year = crate::services::naming_engine::year_from_date(show_date);
    let quarter = crate::services::naming_engine::quarter_from_date(show_date);
    let session_token = crate::services::naming_engine::normalize_token(session);
    let dir = crate::config::render_template(
        template,
        &[
            ("year", year),
            ("quarter", quarter),
            ("show_name", show_name.into()),
            ("session", session_token),
            ("type", type_folder.into()),
        ],
    );
    let mut dir = dir.trim().trim_end_matches('/').to_string();
    if !dir.starts_with('/') {
        dir = format!("/{dir}");
    }
    format!("{dir}/{filename}")
}

/// The worker reads these words to decide between waiting and failing.
fn worded(e: Error) -> anyhow::Error {
    match e {
        Error::SignedOut => anyhow::anyhow!("Dropbox is not connected. Connect it again."),
        e if e.is_temporary() => anyhow::anyhow!("Dropbox network error: {e}"),
        e => anyhow::anyhow!("{e}"),
    }
}

pub fn upload_file(
    app_key: &str,
    local: &Path,
    dest_path: &str,
    checkpoint: Option<UploadCheckpoint>,
    on_progress: impl FnMut(u64, u64, f64, Option<String>),
) -> Result<(u64, Option<UploadCheckpoint>, RemoteMeta)> {
    let Some(refresh) = load_refresh() else { bail!("Dropbox is not connected. Connect it again.") };
    let client = Client::new(Endpoints::default(), app_key, &refresh).map_err(worded)?;
    upload_with(&client, local, dest_path, checkpoint, on_progress)
}

fn upload_with(
    client: &Client,
    local: &Path,
    dest_path: &str,
    checkpoint: Option<UploadCheckpoint>,
    mut on_progress: impl FnMut(u64, u64, f64, Option<String>),
) -> Result<(u64, Option<UploadCheckpoint>, RemoteMeta)> {
    if !local.exists() {
        bail!("Verified staging file is missing: {}", local.display());
    }
    let total = std::fs::metadata(local)?.len();
    if total == 0 {
        bail!("Refusing to upload an empty staging file");
    }
    let hash = hash_file(local)?;
    let same = |there: &show_drop::dropbox::RemoteFile| -> Result<RemoteMeta> {
        if there.hash != hash {
            bail!("Dropbox already has a different file at {dest_path}. It was not replaced.");
        }
        Ok(RemoteMeta { path: dest_path.into(), size: there.size, content_hash: Some(there.hash.clone()) })
    };
    if let Some(there) = client.file(dest_path).map_err(worded)? {
        let meta = same(&there)?;
        on_progress(total, total, 100.0, None);
        return Ok((total, None, meta));
    }
    let (mut session, mut offset) = match checkpoint {
        Some(c) if c.offset <= total && !c.session_id.is_empty() => (c.session_id, c.offset),
        _ => (client.upload_start().map_err(worded)?, 0),
    };
    let mut file = File::open(local)?;
    let mut buf = vec![0u8; CHUNK];
    while offset < total {
        let n = (total - offset).min(CHUNK as u64) as usize;
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut buf[..n])?;
        match client.upload_append(&session, offset, &buf[..n]) {
            Ok(()) => offset += n as u64,
            // Dropbox knows best how much of the file it has.
            Err(e) => match correct_offset(&e) {
                Some(at) if at <= total && at != offset => offset = at,
                _ if e.has("not_found") || e.has("closed") => (session, offset) = (client.upload_start().map_err(worded)?, 0),
                _ => return Err(worded(e)),
            },
        }
        let mark = serde_json::to_string(&UploadCheckpoint { session_id: session.clone(), offset })?;
        on_progress(offset, total, offset as f64 / total as f64 * 100.0, Some(mark));
    }
    let there = match client.upload_finish(&session, offset, dest_path, None) {
        Ok(there) => there,
        // The answer can get lost after the file is saved, so look before failing.
        Err(e) => match client.file(dest_path) {
            Ok(Some(there)) => there,
            _ => return Err(worded(e)),
        },
    };
    let meta = same(&there)?;
    on_progress(total, total, 100.0, None);
    Ok((total, None, meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sign-in has to outlive the app, which only a real Keychain can show.
    #[cfg(target_os = "macos")]
    #[test]
    fn sign_ins_are_kept_in_the_keychain() {
        use show_drop::desk::Vault;
        Keychain.set("made-up").unwrap();
        assert_eq!(Keychain.get().as_deref(), Some("made-up"));
        Keychain.clear();
        assert_eq!(Keychain.get(), None);
    }

    #[test]
    fn dropbox_path_has_leading_slash() {
        let p = dropbox_path(
            "Shows/{year}/{quarter}/{show_name}/Records/{session}/{type}",
            "Electricities",
            "2026-04-01",
            "Closing Session",
            "ISO",
            "clip.mp4",
        );
        assert!(p.starts_with('/'));
        assert!(p.contains("/2026/Q2/"));
        assert!(p.contains("Closing_Session"));
        assert!(p.ends_with("/clip.mp4"));
    }
}
