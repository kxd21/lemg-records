use anyhow::{bail, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

const KEYRING_SERVICE: &str = "com.lemg.records";
const KEYRING_USER: &str = "dropbox-refresh";
const KEYRING_SECRET: &str = "dropbox-app-secret";
const CHUNK: usize = 8 * 1024 * 1024;
/// Fixed loopback port so the Dropbox app redirect URI can be registered once.
pub const OAUTH_PORT: u16 = 53682;
pub const OAUTH_REDIRECT: &str = "http://127.0.0.1:53682/oauth";

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    #[allow(dead_code)]
    expires_in: Option<u64>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DropboxProbe {
    pub connected: bool,
    pub account: Option<String>,
    pub email: Option<String>,
    pub message: String,
    pub redirect_uri: String,
}

pub fn is_connected() -> bool {
    load_refresh().is_some()
}

pub fn disconnect() {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) {
        let _ = entry.delete_credential();
    }
}

fn load_refresh() -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .ok()
        .and_then(|e| e.get_password().ok())
        .filter(|s| !s.is_empty())
}

fn save_refresh(token: &str) -> Result<()> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    entry
        .set_password(token)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

fn save_secret(secret: &str) -> Result<()> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_SECRET)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    if secret.trim().is_empty() {
        let _ = entry.delete_credential();
        return Ok(());
    }
    entry
        .set_password(secret.trim())
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

/// Persist optional Dropbox app secret for token refresh (Keychain).
pub fn store_app_secret(secret: &str) {
    let _ = save_secret(secret);
}

fn load_secret() -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_SECRET)
        .ok()
        .and_then(|e| e.get_password().ok())
        .filter(|s| !s.is_empty())
}

pub fn connect(app_key: &str, app_secret: Option<&str>, open_url: impl FnOnce(&str) -> Result<()>) -> Result<()> {
    let app_key = app_key.trim();
    if app_key.is_empty() {
        bail!("Set a Dropbox app key in Settings first");
    }
    if app_key.starts_with("http://") || app_key.starts_with("https://") {
        bail!(
            "That looks like the redirect URI, not the App key. Paste the App key from the Dropbox app console (Settings tab). The redirect URI goes only into Dropbox → OAuth 2 → Redirect URIs."
        );
    }
    if app_key.contains(' ') || app_key.len() < 8 {
        bail!("Dropbox App key looks invalid. Copy the App key from https://www.dropbox.com/developers/apps");
    }
    // Bind IPv4 loopback. Also try IPv6 so Safari/Chrome localhost redirects are caught.
    let listener = match TcpListener::bind(("127.0.0.1", OAUTH_PORT)) {
        Ok(l) => l,
        Err(e) => bail!(
            "Could not bind Dropbox OAuth on port {OAUTH_PORT} ({e}). Close anything using that port and try again."
        ),
    };
    let v6 = TcpListener::bind(("::1", OAUTH_PORT)).ok();
    let redirect = OAUTH_REDIRECT.to_string();
    let mut verifier_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut verifier_bytes);
    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    // Do NOT pass `scope=` — Dropbox then requests whatever permissions are
    // already enabled on the app. Passing scopes that are not enabled makes
    // Dropbox show an error page and never redirect back here.
    let url = format!(
        "https://www.dropbox.com/oauth2/authorize?client_id={}&response_type=code&token_access_type=offline&code_challenge={}&code_challenge_method=S256&redirect_uri={}",
        urlencoding::encode(app_key),
        challenge,
        urlencoding::encode(&redirect),
    );
    open_url(&url)?;

    listener.set_nonblocking(true)?;
    if let Some(ref v6) = v6 {
        let _ = v6.set_nonblocking(true);
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        loop {
            if let Some(req) = try_accept(&listener) {
                if is_oauth_callback(&req) {
                    let _ = tx.send(Ok(req));
                    return;
                }
                // Ignore favicon / health probes; keep waiting for /oauth?code=
            }
            if let Some(ref v6) = v6 {
                if let Some(req) = try_accept(v6) {
                    if is_oauth_callback(&req) {
                        let _ = tx.send(Ok(req));
                        return;
                    }
                }
            }
            if started.elapsed() > Duration::from_secs(180) {
                let _ = tx.send(Err(anyhow::anyhow!(
                    "Dropbox sign-in timed out. Keep Settings open, click Connect Dropbox, then click Allow in the browser. If the browser shows an error, enable files/account permissions on the Dropbox app and try again."
                )));
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    });

    let req = rx
        .recv()
        .map_err(|_| anyhow::anyhow!("OAuth listener ended unexpectedly"))??;
    if let Some(err) = parse_oauth_error(&req) {
        bail!("Dropbox denied access: {err}");
    }
    let code = parse_oauth_code(&req).ok_or_else(|| {
        anyhow::anyhow!(
            "Dropbox did not return an auth code. In the Dropbox app console, OAuth 2 redirect URI must be exactly {OAUTH_REDIRECT} (no trailing slash, use 127.0.0.1 not localhost)."
        )
    })?;
    finish_code_exchange(app_key, app_secret, &code, &redirect, &verifier)
}

/// Finish connect when the user pastes the browser redirect URL or raw code.
pub fn connect_with_code(
    app_key: &str,
    app_secret: Option<&str>,
    code_or_url: &str,
    verifier: &str,
) -> Result<()> {
    let app_key = app_key.trim();
    if app_key.is_empty() {
        bail!("Set a Dropbox app key in Settings first");
    }
    let raw = code_or_url.trim();
    let code = if raw.contains("code=") {
        raw.split("code=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .map(|c| {
                urlencoding::decode(c)
                    .unwrap_or(std::borrow::Cow::Borrowed(c))
                    .into_owned()
            })
            .unwrap_or_default()
    } else {
        raw.to_string()
    };
    if code.is_empty() {
        bail!("Paste the full browser URL (starts with http://127.0.0.1:53682/oauth?code=…) or the code alone.");
    }
    finish_code_exchange(app_key, app_secret, &code, OAUTH_REDIRECT, verifier)
}

fn finish_code_exchange(
    app_key: &str,
    app_secret: Option<&str>,
    code: &str,
    redirect: &str,
    verifier: &str,
) -> Result<()> {
    let stored_secret = load_secret();
    let secret = app_secret
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .or(stored_secret.as_deref());
    exchange_code(app_key.trim(), secret, code, redirect, verifier)?;
    if let Some(s) = app_secret.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let _ = save_secret(s);
    }
    // Verify we can actually call the API before reporting success.
    match account_info(app_key) {
        Ok((name, email)) => {
            log::info!("Dropbox connected as {name} ({})", email.unwrap_or_default());
            Ok(())
        }
        Err(e) => {
            // Token saved but API failed — still connected for refresh, surface warning.
            log::warn!("Dropbox token saved but account probe failed: {e}");
            Ok(())
        }
    }
}

/// Start OAuth and return the authorize URL + PKCE verifier so the UI can offer
/// a manual paste fallback if the local callback is missed.
pub fn begin_connect(app_key: &str) -> Result<(String, String)> {
    let app_key = app_key.trim();
    if app_key.is_empty() {
        bail!("Set a Dropbox app key in Settings first");
    }
    if app_key.starts_with("http://") || app_key.starts_with("https://") {
        bail!(
            "That looks like the redirect URI, not the App key. Paste the App key from Dropbox."
        );
    }
    let mut verifier_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut verifier_bytes);
    let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let url = format!(
        "https://www.dropbox.com/oauth2/authorize?client_id={}&response_type=code&token_access_type=offline&code_challenge={}&code_challenge_method=S256&redirect_uri={}",
        urlencoding::encode(app_key),
        challenge,
        urlencoding::encode(OAUTH_REDIRECT),
    );
    Ok((url, verifier))
}

fn try_accept(listener: &TcpListener) -> Option<String> {
    match listener.accept() {
        Ok((mut stream, _)) => {
            use std::io::{Read as IoRead, Write};
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let mut buf = [0u8; 16384];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let body = if is_oauth_callback(&req) {
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style=\"font-family:system-ui;padding:40px;background:#111;color:#eee\"><h1>LEMG Records</h1><p>Dropbox connected. You can close this tab and return to the app.</p></body></html>".as_slice()
            } else {
                b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".as_slice()
            };
            let _ = stream.write_all(body);
            Some(req)
        }
        Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => None,
        Err(_) => None,
    }
}

fn is_oauth_callback(req: &str) -> bool {
    let first = req.lines().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("");
    path.contains("/oauth") && (path.contains("code=") || path.contains("error="))
}

fn parse_oauth_code(req: &str) -> Option<String> {
    let first = req.lines().next()?;
    let path = first.split_whitespace().nth(1)?;
    let qs = path.split_once('?')?.1;
    for pair in qs.split('&') {
        if let Some(v) = pair.strip_prefix("code=") {
            return Some(
                urlencoding::decode(v)
                    .unwrap_or(std::borrow::Cow::Borrowed(v))
                    .into_owned(),
            );
        }
    }
    None
}

fn parse_oauth_error(req: &str) -> Option<String> {
    let first = req.lines().next()?;
    let path = first.split_whitespace().nth(1)?;
    let qs = path.split_once('?')?.1;
    let mut error = None;
    let mut desc = None;
    for pair in qs.split('&') {
        if let Some(v) = pair.strip_prefix("error=") {
            error = Some(v.to_string());
        }
        if let Some(v) = pair.strip_prefix("error_description=") {
            desc = Some(
                urlencoding::decode(v)
                    .unwrap_or(std::borrow::Cow::Borrowed(v))
                    .into_owned()
                    .replace('+', " "),
            );
        }
    }
    error.map(|e| desc.unwrap_or(e))
}

fn exchange_code(
    app_key: &str,
    app_secret: Option<&str>,
    code: &str,
    redirect: &str,
    verifier: &str,
) -> Result<()> {
    let client = Client::builder().timeout(Duration::from_secs(30)).build()?;
    let secret = app_secret.map(|s| s.trim()).filter(|s| !s.is_empty());
    let mut form = vec![
        ("code", code.to_string()),
        ("grant_type", "authorization_code".into()),
        ("client_id", app_key.to_string()),
        ("redirect_uri", redirect.to_string()),
        ("code_verifier", verifier.to_string()),
    ];
    if let Some(secret) = secret {
        form.push(("client_secret", secret.to_string()));
    }
    let resp = client
        .post("https://api.dropboxapi.com/oauth2/token")
        .form(&form)
        .send()?;
    if !resp.status().is_success() {
        let body = resp.text().unwrap_or_default();
        if body.contains("invalid_client") || body.contains("invalid_app_key") {
            bail!(
                "Dropbox rejected this app key/secret. Paste the App key (and App secret if shown) from https://www.dropbox.com/developers/apps — not the redirect URI. Dropbox said: {body}"
            );
        }
        if body.contains("redirect_uri") {
            bail!(
                "Redirect URI mismatch. In Dropbox, OAuth 2 redirect URIs must include exactly {redirect}. Dropbox said: {body}"
            );
        }
        bail!("Dropbox token exchange failed: {body}");
    }
    let tok: TokenResponse = resp.json()?;
    if let Some(refresh) = tok.refresh_token {
        save_refresh(&refresh)?;
    } else {
        bail!("Dropbox did not return a refresh token. Enable offline access / token_access_type=offline in the Dropbox app.");
    }
    let _ = tok.access_token;
    Ok(())
}

fn access_token(app_key: &str, app_secret: Option<&str>) -> Result<String> {
    let refresh = load_refresh().ok_or_else(|| anyhow::anyhow!("Dropbox is not connected"))?;
    if app_key.trim().is_empty() {
        bail!("Dropbox app key is missing in Settings");
    }
    let client = Client::builder().timeout(Duration::from_secs(30)).build()?;
    let secret = app_secret.map(|s| s.trim()).filter(|s| !s.is_empty());
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh),
        ("client_id", app_key.trim().to_string()),
    ];
    if let Some(secret) = secret {
        form.push(("client_secret", secret.to_string()));
    }
    let resp = client
        .post("https://api.dropboxapi.com/oauth2/token")
        .form(&form)
        .send()?;
    if !resp.status().is_success() {
        let body = resp.text().unwrap_or_default();
        bail!("Dropbox auth expired or app key/secret mismatch. Reconnect in Settings. {body}");
    }
    let tok: TokenResponse = resp.json()?;
    Ok(tok.access_token)
}

fn token_for_app(app_key: &str) -> Result<String> {
    access_token(app_key, load_secret().as_deref())
}

pub fn probe(app_key: &str) -> DropboxProbe {
    let redirect_uri = OAUTH_REDIRECT.to_string();
    if !is_connected() {
        return DropboxProbe {
            connected: false,
            account: None,
            email: None,
            message: if app_key.trim().is_empty() {
                "Enter a Dropbox App key + App secret, register the redirect URI in Dropbox, then click Connect Dropbox.".into()
            } else {
                "App key is saved, but Dropbox is NOT connected yet. Click Connect Dropbox, then click Allow in the browser. Pasting the redirect URI alone does not finish sign-in.".into()
            },
            redirect_uri,
        };
    }
    match account_info(app_key) {
        Ok((name, email)) => DropboxProbe {
            connected: true,
            account: Some(name.clone()),
            email: email.clone(),
            message: match email {
                Some(e) => format!("Connected as {name} ({e})."),
                None => format!("Connected as {name}."),
            },
            redirect_uri,
        },
        Err(e) => DropboxProbe {
            connected: false,
            account: None,
            email: None,
            message: format!("Stored Dropbox credentials failed ({e}). Reconnect."),
            redirect_uri,
        },
    }
}

fn account_info(app_key: &str) -> Result<(String, Option<String>)> {
    let token = token_for_app(app_key)?;
    let client = Client::builder().timeout(Duration::from_secs(20)).build()?;
    let resp = client
        .post("https://api.dropboxapi.com/2/users/get_current_account")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .body("null")
        .send()?;
    if !resp.status().is_success() {
        bail!("{}", resp.text().unwrap_or_default());
    }
    let v: serde_json::Value = resp.json()?;
    let name = v
        .pointer("/name/display_name")
        .and_then(|x| x.as_str())
        .unwrap_or("Dropbox account")
        .to_string();
    let email = v.get("email").and_then(|x| x.as_str()).map(|s| s.to_string());
    Ok((name, email))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct UploadCheckpoint {
    pub session_id: String,
    pub offset: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RemoteMeta {
    pub path: String,
    pub size: u64,
    pub content_hash: Option<String>,
    pub id: Option<String>,
    pub rev: Option<String>,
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

pub fn upload_file(
    app_key: &str,
    local: &Path,
    dest_path: &str,
    checkpoint: Option<UploadCheckpoint>,
    mut on_progress: impl FnMut(u64, u64, f64, Option<String>),
) -> Result<(u64, Option<UploadCheckpoint>, RemoteMeta)> {
    if !local.exists() {
        bail!("Verified staging file is missing: {}", local.display());
    }
    let token = token_for_app(app_key)?;
    let client = Client::builder()
        .timeout(Duration::from_secs(300))
        .build()?;
    let total = std::fs::metadata(local)?.len();
    if total == 0 {
        bail!("Refusing to upload an empty staging file");
    }
    if let Ok(meta) = get_metadata(&token, dest_path) {
        if meta.size == total {
            on_progress(total, total, 100.0, None);
            return Ok((total, None, meta));
        }
    }
    let mut file = File::open(local)?;
    let mut offset = checkpoint.as_ref().map(|c| c.offset).unwrap_or(0);
    let mut session_id = checkpoint.map(|c| c.session_id);
    if offset > total {
        // Stale checkpoint — start over.
        offset = 0;
        session_id = None;
    }
    if offset > 0 {
        file.seek(SeekFrom::Start(offset))?;
    }
    if session_id.is_none() {
        let mut start_buf = vec![0u8; CHUNK.min(total as usize)];
        let n = file.read(&mut start_buf)?;
        start_buf.truncate(n);
        let close = (n as u64) >= total;
        let resp = client
            .post("https://content.dropboxapi.com/2/files/upload_session/start")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/octet-stream")
            .header(
                "Dropbox-API-Arg",
                json!({ "close": close }).to_string(),
            )
            .body(start_buf)
            .send()
            .map_err(|e| anyhow::anyhow!("Dropbox network error: {e}"))?;
        if !resp.status().is_success() {
            bail!("Dropbox upload start failed: {}", resp.text().unwrap_or_default());
        }
        let v: serde_json::Value = resp.json()?;
        session_id = v.get("session_id").and_then(|s| s.as_str()).map(|s| s.to_string());
        offset = n as u64;
        on_progress(
            offset,
            total,
            (offset as f64 / total.max(1) as f64) * 100.0,
            Some(serde_json::to_string(&UploadCheckpoint {
                session_id: session_id.clone().unwrap_or_default(),
                offset,
            })?),
        );
        if close {
            finish(&client, &token, session_id.as_deref().unwrap_or(""), dest_path, offset)?;
            on_progress(total, total, 100.0, None);
            let meta = verify_remote(&token, dest_path, total)?;
            return Ok((total, None, meta));
        }
    }
    let session = session_id.clone().ok_or_else(|| anyhow::anyhow!("missing Dropbox session"))?;
    loop {
        let remaining = total.saturating_sub(offset);
        if remaining == 0 {
            break;
        }
        let take = CHUNK.min(remaining as usize);
        let mut buf = vec![0u8; take];
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        buf.truncate(n);
        let close = offset + n as u64 >= total;
        if close {
            break;
        }
        let arg = json!({
            "cursor": { "session_id": session, "offset": offset },
            "close": false
        });
        let resp = client
            .post("https://content.dropboxapi.com/2/files/upload_session/append_v2")
            .header("Authorization", format!("Bearer {token}"))
            .header("Content-Type", "application/octet-stream")
            .header("Dropbox-API-Arg", arg.to_string())
            .body(buf)
            .send()
            .map_err(|e| anyhow::anyhow!("Dropbox network error: {e}"))?;
        if !resp.status().is_success() {
            let text = resp.text().unwrap_or_default();
            if text.contains("incorrect_offset") {
                bail!("Dropbox session offset error; clear checkpoint and retry the upload");
            }
            bail!("Dropbox append failed: {text}");
        }
        offset += n as u64;
        on_progress(
            offset,
            total,
            (offset as f64 / total.max(1) as f64) * 100.0,
            Some(serde_json::to_string(&UploadCheckpoint {
                session_id: session.clone(),
                offset,
            })?),
        );
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut rest = Vec::new();
    file.read_to_end(&mut rest)?;
    finish_with_body(&client, &token, &session, dest_path, offset, rest)?;
    on_progress(total, total, 100.0, None);
    let meta = verify_remote(&token, dest_path, total)?;
    Ok((total, None, meta))
}

fn get_metadata(token: &str, path: &str) -> Result<RemoteMeta> {
    let client = Client::builder()
        .timeout(Duration::from_secs(60))
        .build()?;
    let resp = client
        .post("https://api.dropboxapi.com/2/files/get_metadata")
        .header("Authorization", format!("Bearer {token}"))
        .json(&json!({ "path": path }))
        .send()
        .map_err(|e| anyhow::anyhow!("Dropbox network error: {e}"))?;
    if !resp.status().is_success() {
        bail!("Dropbox metadata failed: {}", resp.text().unwrap_or_default());
    }
    let v: serde_json::Value = resp.json()?;
    Ok(RemoteMeta {
        path: v
            .get("path_display")
            .or_else(|| v.get("path_lower"))
            .and_then(|x| x.as_str())
            .unwrap_or(path)
            .to_string(),
        size: v.get("size").and_then(|x| x.as_u64()).unwrap_or(0),
        content_hash: v
            .get("content_hash")
            .and_then(|x| x.as_str())
            .map(|s| s.to_string()),
        id: v.get("id").and_then(|x| x.as_str()).map(|s| s.to_string()),
        rev: v.get("rev").and_then(|x| x.as_str()).map(|s| s.to_string()),
    })
}

fn verify_remote(token: &str, path: &str, expected_size: u64) -> Result<RemoteMeta> {
    let meta = get_metadata(token, path)?;
    if meta.size != expected_size {
        bail!(
            "Dropbox remote size mismatch: expected {expected_size} bytes, remote has {}",
            meta.size
        );
    }
    if meta.content_hash.is_none() {
        bail!("Dropbox remote metadata missing content_hash after upload");
    }
    Ok(meta)
}

fn finish(client: &Client, token: &str, session: &str, dest: &str, offset: u64) -> Result<()> {
    finish_with_body(client, token, session, dest, offset, Vec::new())
}

fn finish_with_body(
    client: &Client,
    token: &str,
    session: &str,
    dest: &str,
    offset: u64,
    body: Vec<u8>,
) -> Result<()> {
    let arg = json!({
        "cursor": { "session_id": session, "offset": offset },
        "commit": { "path": dest, "mode": "add", "autorename": false, "mute": true }
    });
    let resp = client
        .post("https://content.dropboxapi.com/2/files/upload_session/finish")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/octet-stream")
        .header("Dropbox-API-Arg", arg.to_string())
        .body(body)
        .send()
        .map_err(|e| anyhow::anyhow!("Dropbox network error: {e}"))?;
    if resp.status().is_success() {
        return Ok(());
    }
    let text = resp.text().unwrap_or_default();
    if text.contains("conflict") || text.contains("path/conflict") {
        return Ok(());
    }
    bail!("Dropbox finish failed: {text}");
}

#[cfg(test)]
mod tests {
    use super::*;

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
