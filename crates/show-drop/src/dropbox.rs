//! The few Dropbox calls the app needs, with errors sorted into "wait and try
//! again" and "a person has to do something".
use crate::names;
use chrono::NaiveDate;
use reqwest::blocking::{Client as Http, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const RECORDS_FOLDER: &str = "LEMG - Event Records";

#[derive(Debug, Clone)]
pub struct Endpoints {
    pub api: String,
    pub content: String,
    pub token: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            api: "https://api.dropboxapi.com/2".into(),
            content: "https://content.dropboxapi.com/2".into(),
            token: "https://api.dropboxapi.com/oauth2/token".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// No connection, or it dropped part-way.
    Network(String),
    /// Dropbox asked for a pause of this many seconds.
    Busy(u64),
    Server(String),
    /// Signed out, or access was removed.
    SignedOut,
    /// The Dropbox app is missing a permission.
    Permission(String),
    /// Dropbox understood and said no. `summary` is its own error code.
    Refused { summary: String, body: Value },
    Other(String),
}

impl Error {
    pub fn is_temporary(&self) -> bool {
        match self {
            Error::Network(_) | Error::Busy(_) | Error::Server(_) => true,
            Error::Refused { summary, .. } => summary.contains("too_many_write_operations") || summary.contains("internal_error"),
            _ => false,
        }
    }

    pub fn has(&self, code: &str) -> bool {
        matches!(self, Error::Refused { summary, .. } if summary.contains(code))
    }

    pub fn no_space(&self) -> bool {
        self.has("insufficient_space") || self.has("insufficient_quota")
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Network(_) => write!(f, "Dropbox can't be reached. Check the internet connection."),
            Error::Busy(_) => write!(f, "Dropbox asked us to slow down for a moment."),
            Error::Server(_) => write!(f, "Dropbox is having trouble right now."),
            Error::SignedOut => write!(f, "You're signed out of Dropbox. Connect it again to carry on."),
            Error::Permission(p) => write!(f, "The LEMG Records app in Dropbox needs the \"{p}\" permission turned on, and then you connect again."),
            e if e.no_space() => write!(f, "LEMG's Dropbox is full."),
            Error::Refused { summary, .. } => write!(f, "Dropbox said no ({})", summary.trim_end_matches(['/', '.'])),
            Error::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for Error {}

type Result<T> = std::result::Result<T, Error>;

/// What the Dropbox app must be allowed to do for a whole show to go through.
pub const NEEDS: &[&str] = &["account_info.read", "files.metadata.read", "files.content.read", "files.content.write", "sharing.read", "sharing.write"];

/// One browser sign-in, start to finish. Uses PKCE, so there is no app secret
/// anywhere: not in the app, its settings or this repository.
pub struct SignIn {
    pub url: String,
    pub state: String,
    verifier: String,
    redirect: String,
}

#[derive(Debug, Clone)]
pub struct Granted {
    pub refresh_token: String,
    /// Permissions still switched off in the Dropbox app itself.
    pub missing: Vec<String>,
}

impl SignIn {
    /// `random` must be fresh, unguessable bytes.
    pub fn begin(app_key: &str, redirect: &str, random: &[u8; 48]) -> Self {
        let verifier = hex::encode(&random[..32]);
        let state = hex::encode(&random[32..]);
        let mut url = reqwest::Url::parse("https://www.dropbox.com/oauth2/authorize").unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", app_key)
            .append_pair("response_type", "code")
            .append_pair("token_access_type", "offline")
            .append_pair("code_challenge_method", "S256")
            .append_pair("code_challenge", &url64(&Sha256::digest(verifier.as_bytes())))
            .append_pair("redirect_uri", redirect)
            .append_pair("state", &state);
        Self { url: url.into(), state, verifier, redirect: redirect.into() }
    }

    /// Reads the address the browser came back to. `None`: not ours, keep waiting.
    pub fn code(&self, came_back_to: &str) -> Option<Result<String>> {
        let url = reqwest::Url::parse("http://127.0.0.1").ok()?.join(came_back_to).ok()?;
        let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
        if url.path() != "/oauth" || get("state")? != self.state {
            return None;
        }
        if let Some(e) = get("error") {
            return Some(Err(Error::Other(if e == "access_denied" {
                "You pressed Cancel in Dropbox, so nothing was connected.".into()
            } else {
                format!("Dropbox didn't finish the sign-in ({}).", get("error_description").unwrap_or(e))
            })));
        }
        get("code").map(Ok)
    }

    pub fn finish(&self, ep: &Endpoints, app_key: &str, code: &str) -> Result<Granted> {
        let http = Http::builder().timeout(Duration::from_secs(60)).build().map_err(|e| Error::Other(e.to_string()))?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", app_key),
            ("redirect_uri", self.redirect.as_str()),
            ("code_verifier", self.verifier.as_str()),
        ];
        let v = read(http.post(&ep.token).form(&form).send().map_err(net)?)?;
        let refresh = text(&v, "refresh_token");
        if refresh.is_empty() {
            return Err(Error::Other("Dropbox signed you in but didn't let the app stay signed in. Try connecting again.".into()));
        }
        let have: Vec<&str> = text(&v, "scope").split_whitespace().collect();
        let missing = NEEDS.iter().filter(|n| !have.contains(n)).map(|n| n.to_string()).collect();
        Ok(Granted { refresh_token: refresh.into(), missing })
    }
}

fn url64(bytes: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = c.iter().fold(0u32, |a, b| a << 8 | *b as u32) << (8 * (3 - c.len()));
        for i in 0..=c.len() {
            out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// Header values must be plain ASCII, so "é" goes as `\u00e9`.
pub fn ascii_json(v: &Value) -> String {
    let mut out = String::new();
    for c in v.to_string().chars() {
        if c.is_ascii() && c != '\u{7f}' {
            out.push(c);
        } else {
            let mut b = [0u16; 2];
            for u in c.encode_utf16(&mut b) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

pub struct Auth {
    pub app_key: String,
    pub refresh_token: String,
    access: Mutex<Option<(String, Instant)>>,
}

#[derive(Clone)]
pub struct Client {
    http: Http,
    ep: Endpoints,
    auth: Arc<Auth>,
    /// Shared by every copy of this client.
    path_root: Arc<Mutex<Option<String>>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub email: String,
    /// Id of LEMG's shared team space, when the account belongs to one.
    pub team_space: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteFile {
    /// Path below the folder that was listed.
    pub rel: String,
    pub size: u64,
    pub hash: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Destination {
    /// `/LEMG - Event Records`, as Dropbox spells it.
    pub records: String,
    pub year: String,
    pub year_exists: bool,
    pub quarter: String,
    pub quarter_exists: bool,
    /// Show folders already there that could be this show.
    pub similar: Vec<String>,
    /// The folder is one person's own and not shared with the team.
    pub personal: bool,
}

impl Destination {
    pub fn quarter_path(&self) -> String {
        format!("{}/{}/{}", self.records, self.year, self.quarter)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Link {
    pub url: String,
    pub anyone_can_open: bool,
    pub can_edit: bool,
    pub expires: Option<String>,
    /// It was already there, made by someone else or earlier.
    pub existing: bool,
}

impl Client {
    pub fn new(ep: Endpoints, app_key: &str, refresh_token: &str) -> Result<Self> {
        let http = Http::builder()
            .connect_timeout(Duration::from_secs(20))
            // Notice a connection that died while the Mac slept.
            .tcp_keepalive(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            .build()
            .map_err(|e| Error::Other(e.to_string()))?;
        let auth = Auth { app_key: app_key.into(), refresh_token: refresh_token.into(), access: Mutex::new(None) };
        Ok(Self { http, ep, auth: Arc::new(auth), path_root: Arc::default() })
    }

    /// `refused` is a token Dropbox just turned down. If another upload has
    /// already swapped it for a new one, that one is used.
    fn token(&self, refused: Option<&str>) -> Result<String> {
        let mut slot = self.auth.access.lock().unwrap();
        if let Some((t, until)) = slot.as_ref() {
            if Instant::now() < *until && refused != Some(t) {
                return Ok(t.clone());
            }
        }
        // Dropbox access lasts four hours; long uploads renew it on the way.
        let form = [
            ("grant_type", "refresh_token"),
            ("refresh_token", self.auth.refresh_token.as_str()),
            ("client_id", self.auth.app_key.as_str()),
        ];
        let r = self.http.post(&self.ep.token).timeout(Duration::from_secs(60)).form(&form).send().map_err(net)?;
        let status = r.status().as_u16();
        if status == 429 || status >= 500 {
            return Err(Error::Server(format!("token {status}")));
        }
        if status != 200 {
            return Err(Error::SignedOut);
        }
        let v: Value = r.json().map_err(net)?;
        let t = v["access_token"].as_str().ok_or(Error::SignedOut)?.to_string();
        let life = v["expires_in"].as_u64().unwrap_or(14_400);
        *slot = Some((t.clone(), Instant::now() + Duration::from_secs(life.saturating_sub(300))));
        Ok(t)
    }

    fn send(&self, build: impl Fn(&str) -> reqwest::blocking::RequestBuilder) -> Result<Value> {
        let mut refused: Option<String> = None;
        for _ in 0..3 {
            let token = self.token(refused.as_deref())?;
            let mut req = build(&token).bearer_auth(&token);
            if let Some(ns) = self.root() {
                req = req.header("Dropbox-API-Path-Root", json!({".tag": "root", "root": ns}).to_string());
            }
            match read(req.send().map_err(net)?) {
                Err(Error::SignedOut) => refused = Some(token),
                other => return other,
            }
        }
        Err(Error::SignedOut)
    }

    pub fn rpc(&self, name: &str, arg: &Value) -> Result<Value> {
        let url = format!("{}/{name}", self.ep.api);
        self.send(|_| self.http.post(&url).timeout(Duration::from_secs(90)).header("Content-Type", "application/json").body(arg.to_string()))
    }

    pub fn content(&self, name: &str, arg: &Value, body: &[u8]) -> Result<Value> {
        let url = format!("{}/{name}", self.ep.content);
        self.send(|_| {
            self.http
                .post(&url)
                .header("Content-Type", "application/octet-stream")
                .header("Dropbox-API-Arg", ascii_json(arg))
                .body(body.to_vec())
        })
    }

    /// The team space every call is pointed at, once signed in.
    pub fn root(&self) -> Option<String> {
        self.path_root.lock().unwrap().clone()
    }

    /// Who is signed in. Also points every later call at the team space.
    pub fn sign_in(&self) -> Result<Account> {
        let v = self.rpc("users/get_current_account", &Value::Null)?;
        let root = &v["root_info"];
        let team = root[".tag"] == "team";
        let ns = root["root_namespace_id"].as_str().filter(|_| team).map(str::to_string);
        *self.path_root.lock().unwrap() = ns.clone();
        Ok(Account {
            name: v["name"]["display_name"].as_str().unwrap_or("Dropbox").into(),
            email: v["email"].as_str().unwrap_or("").into(),
            team_space: ns,
        })
    }

    /// Bytes left, when Dropbox says. Unlimited plans report nothing useful.
    pub fn space_left(&self) -> Result<Option<u64>> {
        let v = self.rpc("users/get_space_usage", &Value::Null)?;
        let a = &v["allocation"];
        let (used, cap) = match a[".tag"].as_str() {
            Some("team") => (a["used"].as_u64(), a["allocated"].as_u64()),
            _ => (v["used"].as_u64(), a["allocated"].as_u64()),
        };
        Ok(used.zip(cap).filter(|(_, c)| *c > 0).map(|(u, c)| c.saturating_sub(u)))
    }

    fn list(&self, path: &str, recursive: bool) -> Result<Vec<Value>> {
        let mut v = self.rpc("files/list_folder", &json!({"path": path, "recursive": recursive, "limit": 2000}))?;
        let mut out = Vec::new();
        loop {
            out.extend(v["entries"].as_array().cloned().unwrap_or_default());
            if v["has_more"] != true {
                return Ok(out);
            }
            let cursor = v["cursor"].clone();
            v = self.rpc("files/list_folder/continue", &json!({"cursor": cursor}))?;
        }
    }

    fn folders(&self, path: &str) -> Result<Vec<Value>> {
        Ok(self.list(path, false)?.into_iter().filter(|e| e[".tag"] == "folder").collect())
    }

    /// Find the right year and quarter. Looks only; creates nothing.
    pub fn find_destination(&self, records: &str, start: NaiveDate, end: NaiveDate, client: &str, show: &str) -> Result<Destination> {
        let root = self.folders("")?;
        let hit = root.iter().find(|e| names::key(text(e, "name")) == names::key(records)).ok_or_else(|| {
            Error::Other(format!(
                "Your Dropbox can't see the \"{records}\" folder. Check you signed in with your LEMG account, or ask whoever runs LEMG's Dropbox to add you to it."
            ))
        })?;
        let mut d = Destination {
            records: format!("/{}", text(hit, "name")),
            personal: self.root().is_none() && hit["sharing_info"].is_null() && hit["shared_folder_id"].is_null(),
            year: start.format("%Y").to_string(),
            ..Default::default()
        };
        let q = names::quarter(start);
        d.quarter = names::new_quarter_folder(q).into();
        let years = self.folders(&d.records)?;
        d.year_exists = years.iter().any(|e| text(e, "name").trim() == d.year);
        if !d.year_exists {
            return Ok(d);
        }
        let quarters = self.folders(&format!("{}/{}", d.records, d.year))?;
        let mut found: Vec<&str> = quarters.iter().map(|e| text(e, "name")).filter(|n| names::is_quarter_folder(n, q)).collect();
        found.sort();
        let Some(name) = found.iter().find(|n| **n == d.quarter).or(found.first()) else { return Ok(d) };
        d.quarter = name.to_string();
        d.quarter_exists = true;
        let (ck, sk) = (names::key(client), names::key(show));
        for e in self.folders(&d.quarter_path())? {
            let n = text(&e, "name");
            let Some(p) = names::parse_show_folder(n) else { continue };
            let dates = p.start <= end && p.end >= start;
            let near = (p.start - start).num_days().abs() <= 14;
            let same_client = !ck.is_empty() && names::key(&p.client) == ck;
            let same_show = !sk.is_empty() && names::key(&p.show) == sk;
            if (dates && (same_client || same_show)) || (near && same_client && same_show) {
                d.similar.push(n.to_string());
            }
        }
        Ok(d)
    }

    pub fn files_in(&self, folder: &str) -> Result<Vec<RemoteFile>> {
        let depth = folder.split('/').count();
        let entries = match self.list(folder, true) {
            Err(e) if e.has("not_found") => return Ok(vec![]),
            other => other?,
        };
        Ok(entries
            .iter()
            .filter(|e| e[".tag"] == "file")
            .map(|e| RemoteFile {
                rel: text(e, "path_display").split('/').skip(depth).collect::<Vec<_>>().join("/"),
                size: e["size"].as_u64().unwrap_or(0),
                hash: text(e, "content_hash").into(),
            })
            .collect())
    }

    pub fn file(&self, path: &str) -> Result<Option<RemoteFile>> {
        match self.rpc("files/get_metadata", &json!({"path": path})) {
            Ok(v) if v[".tag"] == "file" => Ok(Some(remote(&v))),
            Ok(_) => Err(Error::Other(format!("There's a folder in Dropbox where a file should go: {path}"))),
            Err(e) if e.has("not_found") => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Fine if it is already there: a coworker may have made it a second ago.
    pub fn make_folder(&self, path: &str) -> Result<()> {
        match self.rpc("files/create_folder_v2", &json!({"path": path, "autorename": false})) {
            Err(e) if e.has("path/conflict/folder") => Ok(()),
            other => other.map(|_| ()),
        }
    }

    pub fn upload_start(&self) -> Result<String> {
        let v = self.content("files/upload_session/start", &json!({"close": false}), &[])?;
        Ok(text(&v, "session_id").to_string())
    }

    pub fn upload_append(&self, session: &str, offset: u64, data: &[u8]) -> Result<()> {
        let arg = json!({"cursor": {"session_id": session, "offset": offset}, "close": false});
        self.content("files/upload_session/append_v2", &arg, data).map(|_| ())
    }

    /// Never replaces a file: Dropbox refuses if the name is taken.
    pub fn upload_finish(&self, session: &str, offset: u64, path: &str, modified: Option<String>) -> Result<RemoteFile> {
        let mut commit = json!({"path": path, "mode": "add", "autorename": false, "mute": true, "strict_conflict": true});
        if let Some(m) = modified {
            commit["client_modified"] = m.into();
        }
        let arg = json!({"cursor": {"session_id": session, "offset": offset}, "commit": commit});
        self.content("files/upload_session/finish", &arg, &[]).map(|v| remote(&v))
    }

    /// A link the client can open without a Dropbox account: view and
    /// download only. Uses the one already there if there is one.
    pub fn client_link(&self, folder: &str) -> Result<Link> {
        let arg = json!({"path": folder, "settings": {"audience": "public", "access": "viewer", "allow_download": true}});
        let mut made = self.rpc("sharing/create_shared_link_with_settings", &arg);
        if made.as_ref().is_err_and(|e| e.has("settings_error")) {
            // Some plans don't let an app choose these. Viewing only is the default.
            made = self.rpc("sharing/create_shared_link_with_settings", &json!({"path": folder}));
        }
        match made {
            Ok(v) => Ok(link(&v, false)),
            Err(e) if e.has("shared_link_already_exists") => {
                let v = self.rpc("sharing/list_shared_links", &json!({"path": folder, "direct_only": true}))?;
                let mut all: Vec<Link> = v["links"].as_array().into_iter().flatten().map(|l| link(l, true)).filter(|l| !l.url.is_empty()).collect();
                all.sort_by_key(|l| (!l.anyone_can_open, l.can_edit, l.expires.is_some()));
                all.into_iter().next().ok_or_else(|| Error::Other("Dropbox says this folder already has a link but won't show it. Copy it from the folder's Share button in Dropbox.".into()))
            }
            Err(e) if e.has("settings_error") => {
                Err(Error::Other("LEMG's Dropbox is set so links only open for people on the team. A Dropbox admin can change that in the sharing settings.".into()))
            }
            Err(e) if e.has("access_denied") => {
                Err(Error::Other("Your Dropbox account isn't allowed to make links for this folder. Ask whoever runs LEMG's Dropbox.".into()))
            }
            Err(e) => Err(e),
        }
    }
}

fn link(v: &Value, existing: bool) -> Link {
    let p = &v["link_permissions"];
    let who = p["effective_audience"][".tag"].as_str().or(p["resolved_visibility"][".tag"].as_str()).unwrap_or("");
    let level = p["link_access_level"][".tag"].as_str().unwrap_or("viewer");
    Link {
        url: text(v, "url").into(),
        anyone_can_open: who == "public" && p["require_password"] != true,
        can_edit: level == "editor",
        expires: v["expires"].as_str().map(str::to_string),
        existing,
    }
}

fn remote(v: &Value) -> RemoteFile {
    RemoteFile { rel: text(v, "name").into(), size: v["size"].as_u64().unwrap_or(0), hash: text(v, "content_hash").into() }
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn net(e: reqwest::Error) -> Error {
    Error::Network(e.to_string())
}

fn read(r: Response) -> Result<Value> {
    let status = r.status().as_u16();
    let after = r.headers().get("Retry-After").and_then(|h| h.to_str().ok()).and_then(|s| s.parse::<u64>().ok());
    let body = r.text().map_err(net)?;
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let summary = text(&v, "error_summary").to_string();
    match status {
        200..=299 => Ok(v),
        429 => Err(Error::Busy(after.or(v["error"]["retry_after"].as_u64()).unwrap_or(5))),
        500.. => Err(Error::Server(status.to_string())),
        401 if summary.contains("missing_scope") => Err(Error::Permission(text(&v["error"], "required_scope").into())),
        401 => Err(Error::SignedOut),
        409 | 403 => Err(Error::Refused { summary, body: v }),
        // Dropbox answers a permission missing from the app itself this way.
        400 if body.contains("required scope") => {
            let scope = body.split('\'').find(|s| s.contains('.') && !s.contains(' ')).unwrap_or("sharing.write");
            Err(Error::Permission(scope.into()))
        }
        _ => Err(Error::Other(format!("Dropbox didn't accept the request ({status}: {})", body.chars().take(200).collect::<String>()))),
    }
}

/// `correct_offset`, wherever Dropbox nested it.
pub fn correct_offset(e: &Error) -> Option<u64> {
    fn dig(v: &Value) -> Option<u64> {
        match v {
            Value::Object(m) => m.get("correct_offset").and_then(Value::as_u64).or_else(|| m.values().find_map(dig)),
            _ => None,
        }
    }
    match e {
        Error::Refused { body, .. } => dig(body),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_matches_the_published_pkce_example_and_ignores_strangers() {
        // RFC 7636, appendix B.
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(url64(&Sha256::digest(v.as_bytes())), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        let s = SignIn::begin("key", "http://127.0.0.1:53682/oauth", &[7; 48]);
        assert!(s.url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2Foauth") && !s.url.contains(&s.verifier));
        assert!(s.code("/favicon.ico").is_none());
        assert!(s.code("/oauth?code=abc&state=someone-else").is_none());
        assert_eq!(s.code(&format!("/oauth?code=a%2Fb&state={}", s.state)), Some(Ok("a/b".into())));
        assert!(s.code(&format!("/oauth?error=access_denied&state={}", s.state)).unwrap().is_err());
    }

    #[test]
    fn names_with_accents_survive_the_header() {
        let s = ascii_json(&json!({"path": "/Café 🎤/x"}));
        assert!(s.is_ascii());
        assert_eq!(serde_json::from_str::<Value>(&s).unwrap()["path"], "/Café 🎤/x");
    }
}
