//! A stand-in Dropbox and a stand-in show drive. The Dropbox keeps files,
//! folders, upload sessions and links, checks offsets and tokens the way the
//! real one does, and can be told to misbehave.
#![allow(dead_code)]
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fault {
    /// Connection drops before Dropbox hears anything.
    CutBefore,
    /// Dropbox does the work, then the connection drops before the answer.
    CutAfter,
    Status(u16),
}

#[derive(Clone)]
pub struct Stored {
    pub display: String,
    pub hash: String,
    pub size: u64,
}

#[derive(Default)]
pub struct World {
    pub folders: BTreeMap<String, String>,
    pub files: BTreeMap<String, Stored>,
    pub links: BTreeMap<String, Value>,
    pub sessions: BTreeMap<String, Vec<u8>>,
    pub next: u64,
    pub calls: BTreeMap<String, usize>,
    pub bytes_in: u64,
    /// (endpoint, nth call from now, what happens)
    pub faults: Vec<(String, usize, Fault)>,
    pub offline: bool,
    pub signed_out: bool,
    pub full: bool,
    pub team_only_links: bool,
    pub missing_scope: Option<String>,
    pub token: u64,
    pub expire_after: Option<usize>,
    /// Uses of each access token handed out.
    pub uses: BTreeMap<String, usize>,
    pub refreshes: usize,
    pub no_team_folder: bool,
    /// Milliseconds every upload call takes.
    pub slow: u64,
    /// Signed in as someone outside the team.
    pub email: Option<String>,
}

impl World {
    pub fn tree(&self) -> Vec<String> {
        self.files.values().map(|f| f.display.clone()).collect()
    }
    pub fn mkdir(&mut self, p: &str) {
        let mut so_far = String::new();
        for part in p.split('/').filter(|s| !s.is_empty()) {
            so_far = format!("{so_far}/{part}");
            self.folders.entry(so_far.to_lowercase()).or_insert(so_far.clone());
        }
    }
    pub fn put(&mut self, p: &str, bytes: &[u8]) {
        self.mkdir(p.rsplit_once('/').unwrap().0);
        self.files.insert(p.to_lowercase(), Stored { display: p.into(), hash: content_hash(bytes), size: bytes.len() as u64 });
    }
}

/// Written separately from the app's own version, on purpose.
pub fn content_hash(data: &[u8]) -> String {
    let blocks: Vec<u8> = data.chunks(4 * 1024 * 1024).flat_map(|b| Sha256::digest(b).to_vec()).collect();
    hex::encode(Sha256::digest(blocks))
}

pub struct Mock {
    pub world: Arc<Mutex<World>>,
    pub url: String,
}

pub const TEAM: &str = "777";

impl Mock {
    pub fn start() -> Self {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        let mut w = World::default();
        for p in ["/LEMG - Event Records/2025", "/LEMG - Event Records/2026/Q3(JULY - SEP)", "/Someone Else"] {
            w.mkdir(p);
        }
        let world = Arc::new(Mutex::new(w));
        let shared = world.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let w = shared.clone();
                std::thread::spawn(move || {
                    let _ = serve(s, &w);
                });
            }
        });
        Self { world, url }
    }

    pub fn endpoints(&self) -> show_drop::dropbox::Endpoints {
        show_drop::dropbox::Endpoints { api: format!("{}/2", self.url), content: format!("{}/2", self.url), token: format!("{}/token", self.url) }
    }

    pub fn client(&self) -> show_drop::dropbox::Client {
        let c = show_drop::dropbox::Client::new(self.endpoints(), "test-key", "refresh-me").unwrap();
        c.sign_in().unwrap();
        c
    }

    pub fn w(&self) -> std::sync::MutexGuard<'_, World> {
        self.world.lock().unwrap()
    }
}

fn serve(s: TcpStream, world: &Mutex<World>) -> std::io::Result<()> {
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    let mut r = BufReader::new(s.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
    let mut head: BTreeMap<String, String> = BTreeMap::new();
    loop {
        let mut h = String::new();
        r.read_line(&mut h)?;
        if h.trim().is_empty() {
            break;
        }
        assert!(h.is_ascii(), "headers must be plain ASCII");
        if let Some((k, v)) = h.split_once(':') {
            head.insert(k.to_lowercase(), v.trim().to_string());
        }
    }
    let mut body = vec![0u8; head.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0)];
    r.read_exact(&mut body)?;
    let name = path.trim_start_matches("/2/").trim_start_matches('/').to_string();

    let fault = {
        let mut w = world.lock().unwrap();
        *w.calls.entry(name.clone()).or_default() += 1;
        if w.offline {
            return Ok(());
        }
        let mut hit = None;
        w.faults.retain_mut(|(n, left, f)| {
            if *n != name || hit.is_some() {
                return true;
            }
            if *left == 0 {
                hit = Some(*f);
                return false;
            }
            *left -= 1;
            true
        });
        hit
    };
    if fault == Some(Fault::CutBefore) {
        return Ok(());
    }
    let slow = world.lock().unwrap().slow;
    if name.starts_with("files/upload") {
        std::thread::sleep(Duration::from_millis(slow));
    }
    let (code, out) = match fault {
        Some(Fault::Status(c)) => (c, json!({"error_summary": "scripted/", "error": {"retry_after": 0}})),
        _ => answer(&name, &head, &body, &mut world.lock().unwrap()),
    };
    if fault == Some(Fault::CutAfter) {
        return Ok(());
    }
    let text = out.to_string();
    let mut s = s;
    write!(s, "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len())
}

fn no(summary: &str) -> (u16, Value) {
    (409, json!({"error_summary": format!("{summary}/.."), "error": {".tag": summary.split('/').next().unwrap()}}))
}

fn meta(f: &Stored) -> Value {
    json!({".tag": "file", "name": f.display.rsplit('/').next().unwrap(), "path_display": f.display, "path_lower": f.display.to_lowercase(), "size": f.size, "content_hash": f.hash})
}

fn answer(name: &str, head: &BTreeMap<String, String>, body: &[u8], w: &mut World) -> (u16, Value) {
    if name == "token" {
        let form = String::from_utf8_lossy(body);
        if form.contains("grant_type=authorization_code") {
            assert!(!form.contains("secret"), "no secret is ever sent");
            if !form.contains("code=good") || !form.contains("code_verifier=") {
                return (400, json!({"error": "invalid_grant"}));
            }
            return (200, json!({"access_token": "x", "refresh_token": "refresh-me", "scope": "account_info.read files.metadata.read files.content.read files.content.write"}));
        }
        if w.signed_out || !form.contains("refresh_token=refresh-me") || !form.contains("client_id=test-key") {
            return (400, json!({"error": "invalid_grant"}));
        }
        assert!(!form.contains("secret"), "no secret is ever sent");
        w.token += 1;
        w.refreshes += 1;
        let t = format!("t{}", w.token);
        w.uses.insert(t.clone(), 0);
        return (200, json!({"access_token": t, "expires_in": 14400}));
    }
    let limit = w.expire_after.unwrap_or(usize::MAX);
    let good = head.get("authorization").and_then(|h| h.strip_prefix("Bearer ")).and_then(|t| w.uses.get_mut(t)).is_some_and(|n| {
        *n += 1;
        *n <= limit
    });
    if !good || w.signed_out {
        return (401, json!({"error_summary": "expired_access_token/", "error": {".tag": "expired_access_token"}}));
    }
    let content = name.starts_with("files/upload_session");
    let arg: Value = if content { serde_json::from_str(&head["dropbox-api-arg"]).unwrap() } else { serde_json::from_slice(body).unwrap_or(Value::Null) };
    if name == "users/get_current_account" {
        return (200, json!({"name": {"display_name": "Test Coworker"}, "email": w.email.as_deref().unwrap_or("someone@example.com"),
            "root_info": {".tag": if w.email.is_some() { "user" } else { "team" }, "root_namespace_id": if w.email.is_some() { "9" } else { TEAM }, "home_namespace_id": "1", "home_path": "/Someone Else"}}));
    }
    // Without this header the real one shows a person's own folder instead.
    let rooted = head.get("dropbox-api-path-root").map(|h| serde_json::from_str::<Value>(h).unwrap()["root"] == TEAM);
    if rooted != Some(true) {
        return no("path/not_found");
    }
    if let Some(scope) = &w.missing_scope {
        if scope.starts_with(name.split('/').next().unwrap()) {
            return (401, json!({"error_summary": "missing_scope/", "error": {".tag": "missing_scope", "required_scope": scope}}));
        }
    }
    let path = arg["path"].as_str().unwrap_or("").to_string();
    let low = path.to_lowercase();
    match name {
        "users/get_space_usage" => (200, json!({"used": 1, "allocation": {".tag": "team", "used": 1000, "allocated": 5_000_000_000u64}})),
        "files/list_folder" => {
            if !path.is_empty() && !w.folders.contains_key(&low) {
                return no("path/not_found");
            }
            let deep = arg["recursive"] == true;
            let under = |p: &str| p.strip_prefix(&low).and_then(|r| r.strip_prefix('/')).is_some_and(|r| deep || !r.contains('/'));
            let mut e: Vec<Value> = w.folders.iter().filter(|(k, v)| under(k) && !(w.no_team_folder && v.starts_with("/LEMG"))).map(|(_, v)| json!({".tag": "folder", "name": v.rsplit('/').next().unwrap(), "path_display": v})).collect();
            e.extend(w.files.iter().filter(|(k, _)| under(k)).map(|(_, f)| meta(f)));
            // Two at a time, so paging always gets used.
            page(e, 0)
        }
        "files/list_folder/continue" => {
            let c: Value = serde_json::from_str(arg["cursor"].as_str().unwrap()).unwrap();
            page(c["all"].as_array().unwrap().clone(), c["at"].as_u64().unwrap() as usize)
        }
        "files/get_metadata" => match (w.files.get(&low), w.folders.get(&low)) {
            (Some(f), _) => (200, meta(f)),
            (_, Some(_)) => (200, json!({".tag": "folder"})),
            _ => no("path/not_found"),
        },
        "files/create_folder_v2" => {
            if w.folders.contains_key(&low) {
                return no("path/conflict/folder");
            }
            w.mkdir(&path);
            (200, json!({"metadata": {"name": path}}))
        }
        "files/upload_session/start" => {
            if w.full {
                return no("insufficient_quota");
            }
            w.next += 1;
            let id = format!("s{}", w.next);
            w.sessions.insert(id.clone(), body.to_vec());
            (200, json!({"session_id": id}))
        }
        "files/upload_session/append_v2" => {
            let c = &arg["cursor"];
            let Some(s) = w.sessions.get_mut(c["session_id"].as_str().unwrap()) else { return no("not_found") };
            if c["offset"].as_u64() != Some(s.len() as u64) {
                return (409, json!({"error_summary": "incorrect_offset/..", "error": {".tag": "incorrect_offset", "correct_offset": s.len()}}));
            }
            s.extend_from_slice(body);
            w.bytes_in += body.len() as u64;
            (200, Value::Null)
        }
        "files/upload_session/finish" => {
            let id = arg["cursor"]["session_id"].as_str().unwrap().to_string();
            let to = arg["commit"]["path"].as_str().unwrap().to_string();
            assert_eq!(arg["commit"]["mode"], "add", "the app must never overwrite");
            assert_eq!(arg["commit"]["autorename"], false);
            assert!(!to.contains(['\\', ':', '?', '*', '"', '<', '>', '|']), "bad name {to}");
            let Some(s) = w.sessions.get(&id) else { return no("lookup_failed/not_found") };
            if arg["cursor"]["offset"].as_u64() != Some(s.len() as u64) {
                return (409, json!({"error_summary": "lookup_failed/incorrect_offset/..", "error": {".tag": "lookup_failed", "lookup_failed": {".tag": "incorrect_offset", "correct_offset": s.len()}}}));
            }
            if w.files.contains_key(&to.to_lowercase()) {
                return no("path/conflict/file");
            }
            let data = w.sessions.remove(&id).unwrap();
            w.put(&to, &data);
            (200, meta(&w.files[&to.to_lowercase()]))
        }
        "sharing/create_shared_link_with_settings" => {
            if w.links.contains_key(&low) {
                return no("shared_link_already_exists");
            }
            if w.team_only_links && arg["settings"]["audience"] == "public" {
                return no("settings_error/not_authorized");
            }
            let audience = arg["settings"]["audience"].as_str().unwrap_or(if w.team_only_links { "team" } else { "public" });
            let l = json!({"url": format!("https://www.dropbox.com/scl/fo/test{}", w.links.len()), "link_permissions": {
                "effective_audience": {".tag": audience}, "link_access_level": {".tag": "viewer"}}});
            w.links.insert(low, l.clone());
            (200, l)
        }
        "sharing/list_shared_links" => (200, json!({"links": w.links.get(&low).into_iter().collect::<Vec<_>>()})),
        other => panic!("the app called {other}, which the stand-in doesn't know"),
    }
}

fn page(all: Vec<Value>, at: usize) -> (u16, Value) {
    let end = (at + 2).min(all.len());
    let more = end < all.len();
    (200, json!({"entries": all[at..end], "has_more": more, "cursor": json!({"all": all, "at": end}).to_string()}))
}

// ---- Stand-in show drive ----------------------------------------------------

static TZ: Once = Once::new();
pub fn eastern() {
    TZ.call_once(|| std::env::set_var("TZ", "America/New_York"));
}

pub struct Drive {
    pub dir: tempfile::TempDir,
}

/// "2026-11-19 09:00" Eastern → world time.
fn utc(at: &str) -> chrono::DateTime<chrono::Utc> {
    use chrono::TimeZone;
    eastern();
    chrono::Local.from_local_datetime(&chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").unwrap()).unwrap().to_utc()
}

/// Tests that have to look at a picture need it. Everything else runs without.
pub fn have_ffmpeg() -> bool {
    static HAVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *HAVE.get_or_init(|| {
        let have = Command::new("ffmpeg").arg("-version").output().is_ok();
        assert!(have || std::env::var("SHOW_DROP_NEEDS_FFMPEG").is_err(), "this machine should have FFmpeg");
        have
    })
}

/// The smallest file with a real index: right length, date and codec, no picture.
fn bare_mp4(at: chrono::DateTime<chrono::Utc>, secs: u32, codec: &[u8; 4], salt: &str) -> Vec<u8> {
    fn atom(kind: &[u8; 4], body: &[&[u8]]) -> Vec<u8> {
        let body = body.concat();
        [&(body.len() as u32 + 8).to_be_bytes()[..], kind, &body].concat()
    }
    let made = (at.timestamp() + 2_082_844_800) as u32;
    let mut mvhd = vec![0u8; 100];
    mvhd[4..8].copy_from_slice(&made.to_be_bytes());
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&(secs * 1000).to_be_bytes());
    let mut hdlr = vec![0u8; 24];
    hdlr[8..12].copy_from_slice(b"vide");
    let mut entry = vec![0u8; 78];
    entry[24..26].copy_from_slice(&1920u16.to_be_bytes());
    entry[26..28].copy_from_slice(&1080u16.to_be_bytes());
    let stsd = atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &atom(codec, &[&entry])]);
    let mdia = atom(b"mdia", &[&atom(b"hdlr", &[&hdlr]), &atom(b"minf", &[&atom(b"stbl", &[&stsd])])]);
    // Index last, as recorders write it, so a cut-off file loses it.
    let picture = salt.as_bytes().repeat(200);
    [atom(b"ftyp", &[b"isom\0\0\0\0"]), atom(b"mdat", &[&picture]), atom(b"moov", &[&atom(b"mvhd", &[&mvhd]), &atom(b"trak", &[&mdia])])].concat()
}

impl Drive {
    pub fn new() -> Self {
        eastern();
        Self { dir: tempfile::tempdir().unwrap() }
    }
    pub fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// A real, playable recording. `look` changes the picture so no two match.
    pub fn film(&self, rel: &str, start: &str, minutes: u32, look: &str) -> PathBuf {
        self.film_with(rel, start, minutes, look, &["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"])
    }

    pub fn film_with(&self, rel: &str, start: &str, minutes: u32, look: &str, codec: &[&str]) -> PathBuf {
        let p = self.at(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let t = utc(start);
        let secs = minutes * 60;
        let video = if look == "black" { format!("color=black:s=64x36:r=1:d={secs}") } else { format!("testsrc2=s=64x36:r=1:d={secs},hue=h={}", look.bytes().map(|b| b as u32 * 7).sum::<u32>() % 360) };
        if !have_ffmpeg() {
            let tag = if codec.contains(&"prores_ks") { b"apcn" } else { b"avc1" };
            std::fs::write(&p, bare_mp4(t, secs, tag, &format!("{look}{rel}"))).unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified((t + chrono::Duration::seconds(secs as i64)).into()).unwrap();
            return p;
        }
        let out = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", &video, "-metadata", &format!("comment={look}{rel}")])
            .args(["-metadata", &format!("creation_time={}", t.format("%Y-%m-%dT%H:%M:%SZ"))])
            .args(codec)
            .arg(&p)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified((t + chrono::Duration::seconds(secs as i64)).into()).unwrap();
        p
    }

    /// Bytes that only pretend to be footage; for upload tests that need size.
    pub fn bulk(&self, rel: &str, start: &str, len: usize, seed: u8) -> PathBuf {
        let p = self.film(rel, start, 1, &format!("s{seed}"));
        let mut f = std::fs::File::options().append(true).open(&p).unwrap();
        // A "free" atom: players skip it, so the file stays valid.
        let mut x = seed as u32 + 1;
        let mut pad: Vec<u8> = ((len + 8) as u32).to_be_bytes().to_vec();
        pad.extend_from_slice(b"free");
        pad.extend((0..len).map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (x >> 16) as u8
        }));
        f.write_all(&pad).unwrap();
        f.set_modified((utc(start) + chrono::Duration::seconds(60)).into()).unwrap();
        p
    }

    pub fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.at(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// Every file's contents and saved time, to prove nothing was touched.
    pub fn fingerprint(&self) -> BTreeSet<(PathBuf, String, std::time::SystemTime)> {
        walkdir::WalkDir::new(self.dir.path())
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| (e.path().to_path_buf(), content_hash(&std::fs::read(e.path()).unwrap()), e.metadata().unwrap().modified().unwrap()))
            .collect()
    }
}

pub fn scan(paths: &[PathBuf]) -> show_drop::scan::Scan {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let ff = show_drop::media::Ffmpeg::locate(&[]);
    show_drop::scan::scan(paths, ff.as_ref(), &mut show_drop::scan::Progress { on: &mut |_, _, _| {}, stop: &stop }).unwrap()
}

pub fn scan_plain(paths: &[PathBuf]) -> show_drop::scan::Scan {
    let stop = std::sync::atomic::AtomicBool::new(false);
    show_drop::scan::scan(paths, None, &mut show_drop::scan::Progress { on: &mut |_, _, _| {}, stop: &stop }).unwrap()
}

pub fn tos(p: &show_drop::plan::Plan) -> Vec<String> {
    let mut v: Vec<String> = p.all_files().map(|f| f.to.clone()).collect();
    v.sort();
    v
}

pub fn asks(p: &show_drop::plan::Plan) -> Vec<String> {
    p.questions.iter().map(|q| q.id.clone()).collect()
}

pub fn reason<'a>(p: &'a show_drop::plan::Plan, name: &str) -> &'a str {
    &p.left_out.iter().find(|l| l.from.ends_with(name)).unwrap_or_else(|| panic!("{name} was not left out: {:#?}", p.left_out)).reason
}

pub fn path_of(p: &Path) -> Vec<PathBuf> {
    vec![p.to_path_buf()]
}
