//! Everything the screen can ask for, in one place and without a window, so
//! the same code runs in the app and in the tests.
use crate::dropbox::{Account, Client, Destination, Endpoints, Error, Granted, SignIn, RECORDS_FOLDER};
use crate::job::{settle, Job, JobState, Running, Settings, Store};
use crate::media::Ffmpeg;
use crate::plan::{build, Answers, Existing, Plan};
use crate::scan::{scan, Kind, Progress, Scan};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Registered once in the Dropbox app; must match it letter for letter.
pub const REDIRECT: &str = "http://127.0.0.1:53682/oauth";
const PORT: u16 = 53682;

/// Where the Dropbox sign-in is kept: the Mac's Keychain.
pub trait Vault: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, token: &str) -> Result<()>;
    fn clear(&self);
}

pub struct Setup {
    pub dir: PathBuf,
    pub endpoints: Endpoints,
    pub settings: Settings,
    pub vault: Box<dyn Vault>,
    pub open_url: Box<dyn Fn(&str) -> Result<()> + Send + Sync>,
    pub random: fn() -> [u8; 48],
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Me {
    /// Someone has registered the app with Dropbox and given it its key.
    pub app_ready: bool,
    pub connected: bool,
    pub name: String,
    pub email: String,
    pub team: bool,
    pub problem: Option<String>,
    /// The problem is the internet, and passes by itself.
    pub offline: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ScanState {
    pub busy: bool,
    pub doing: String,
    pub done: usize,
    pub total: usize,
}

pub struct Desk {
    set: Setup,
    store: Store,
    /// Held while the app is open. Two copies must never run the same upload.
    lock: Option<std::fs::File>,
    app_key: Mutex<String>,
    extra_ffmpeg: Mutex<Vec<PathBuf>>,
    scanned: Mutex<Option<Arc<Scan>>>,
    scan_state: Mutex<ScanState>,
    scan_stop: AtomicBool,
    signing_in: AtomicBool,
    sign_stop: AtomicBool,
    dest: Mutex<Option<Destination>>,
    existing: Mutex<Option<Existing>>,
    running: Mutex<BTreeMap<String, Arc<Running>>>,
    awake: Mutex<Option<Child>>,
}

impl Desk {
    pub fn open(set: Setup, app_key: &str) -> Result<Arc<Self>> {
        let store = Store::open(&set.dir.join("shows"))?;
        let file = std::fs::File::options().create(true).append(true).open(set.dir.join("shows.lock"))?;
        let lock = file.try_lock().is_ok().then_some(file);
        Ok(Arc::new(Self {
            set,
            store,
            lock,
            app_key: Mutex::new(app_key.trim().into()),
            extra_ffmpeg: Mutex::default(),
            scanned: Mutex::default(),
            scan_state: Mutex::default(),
            scan_stop: AtomicBool::new(false),
            signing_in: AtomicBool::new(false),
            sign_stop: AtomicBool::new(false),
            dest: Mutex::default(),
            existing: Mutex::default(),
            running: Mutex::default(),
            awake: Mutex::default(),
        }))
    }

    pub fn set_app_key(&self, key: &str) {
        *self.app_key.lock().unwrap() = key.trim().into();
    }

    pub fn set_ffmpeg(&self, paths: Vec<PathBuf>) {
        *self.extra_ffmpeg.lock().unwrap() = paths;
    }

    fn ffmpeg(&self) -> Option<Ffmpeg> {
        Ffmpeg::locate(&self.extra_ffmpeg.lock().unwrap())
    }

    /// One door for the screen: a name and its arguments in, JSON out.
    pub fn call(self: &Arc<Self>, name: &str, a: Value) -> Result<Value, String> {
        self.answer(name, a).map_err(|e| format!("{e:#}"))
    }

    fn answer(self: &Arc<Self>, name: &str, a: Value) -> Result<Value> {
        let text = |k: &str| a[k].as_str().map(str::to_string).ok_or_else(|| anyhow!("missing {k}"));
        let answers = || -> Result<Answers> { Ok(serde_json::from_value(a["answers"].clone())?) };
        Ok(match name {
            "me" => json!(self.me()),
            "connect" => json!(self.connect()?),
            "connect_stop" => {
                self.sign_stop.store(true, Ordering::SeqCst);
                Value::Null
            }
            "disconnect" => {
                self.set.vault.clear();
                json!(self.me())
            }
            "drives" => json!(self.drives()),
            "scan" => json!(self.scan(serde_json::from_value(a["paths"].clone())?)?),
            "scan_state" => json!(*self.scan_state.lock().unwrap()),
            "scan_stop" => {
                self.scan_stop.store(true, Ordering::SeqCst);
                Value::Null
            }
            "plan" => json!(self.plan(&answers()?)?),
            "destination" => json!(self.destination(&answers()?)?),
            "start" => self.start(&answers()?)?,
            "jobs" => json!(self.jobs()),
            "pause" => {
                if let Some(r) = self.running.lock().unwrap().get(&text("id")?) {
                    r.stop.store(true, Ordering::SeqCst);
                }
                Value::Null
            }
            "resume" => {
                self.launch(self.saved(&text("id")?)?)?;
                Value::Null
            }
            "settle" => {
                let mut job = self.saved(&text("id")?)?;
                settle(&mut job, &text("file")?, a["keep_both"] == true);
                self.store.save(&job)?;
                if job.open_problems() == 0 {
                    self.launch(job)?;
                }
                Value::Null
            }
            "forget" => {
                self.store.forget(&self.saved(&text("id")?)?)?;
                Value::Null
            }
            "link" => json!(self.link(&text("id")?)?),
            "copy" => json!(self.copy(&text("id")?)?),
            other => bail!("unknown request {other}"),
        })
    }

    // ---- Dropbox account ----------------------------------------------------

    fn client(&self) -> Result<Client, Error> {
        let token = self.set.vault.get().ok_or(Error::SignedOut)?;
        Client::new(self.set.endpoints.clone(), &self.app_key.lock().unwrap(), &token)
    }

    fn signed_in(&self) -> Result<(Client, Account), Error> {
        let c = self.client()?;
        let me = c.sign_in()?;
        Ok((c, me))
    }

    pub fn me(&self) -> Me {
        let app_ready = !self.app_key.lock().unwrap().is_empty();
        if !app_ready || self.set.vault.get().is_none() {
            return Me { app_ready, ..Default::default() };
        }
        match self.signed_in() {
            Ok((_, a)) => Me { app_ready, connected: true, name: a.name, email: a.email, team: a.team_space.is_some(), ..Default::default() },
            Err(Error::SignedOut) => Me { app_ready, problem: Some("Dropbox signed this Mac out. Connect again to carry on.".into()), ..Default::default() },
            // Still connected as far as anyone knows; the internet just isn't there.
            Err(e) => Me { app_ready, connected: true, offline: e.is_temporary(), problem: Some(e.to_string()), ..Default::default() },
        }
    }

    /// Opens Dropbox in the browser and waits for the person to press Allow.
    fn connect(self: &Arc<Self>) -> Result<Me> {
        let key = self.app_key.lock().unwrap().clone();
        if key.is_empty() {
            bail!("This copy of the app hasn't been set up for Dropbox yet. Whoever looks after LEMG Records adds the Dropbox app key once, in Settings.");
        }
        if self.signing_in.swap(true, Ordering::SeqCst) {
            bail!("Dropbox is already open in your browser. Press Allow there.");
        }
        self.sign_stop.store(false, Ordering::SeqCst);
        let got = self.browser(&key);
        self.signing_in.store(false, Ordering::SeqCst);
        let got = got?;
        self.set.vault.set(&got.refresh_token).map_err(|e| anyhow!("Your Mac's Keychain wouldn't save the sign-in ({e}). Press Always Allow if it asks, then connect again."))?;
        let mut me = self.me();
        if !got.missing.is_empty() {
            me.problem = Some(format!(
                "Connected, but the LEMG Records app in Dropbox still needs these turned on under Permissions: {}. Then connect again.",
                got.missing.join(", ")
            ));
        }
        // Uploads that were waiting for a sign-in carry on by themselves.
        for job in self.jobs().into_iter().filter(|j| j.state == JobState::NeedsYou && j.open_problems() == 0) {
            let _ = self.launch(job);
        }
        Ok(me)
    }

    fn browser(&self, key: &str) -> Result<Granted> {
        let listener = TcpListener::bind(("127.0.0.1", PORT))
            .map_err(|_| anyhow!("Another program on this Mac is in the way of the Dropbox sign-in. Restart the Mac and try again."))?;
        listener.set_nonblocking(true)?;
        let signing = SignIn::begin(key, REDIRECT, &(self.set.random)());
        (self.set.open_url)(&signing.url)?;
        let until = Instant::now() + Duration::from_secs(600);
        while Instant::now() < until {
            if self.sign_stop.load(Ordering::SeqCst) {
                bail!("Dropbox wasn't connected.");
            }
            let Ok((mut s, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            };
            let _ = s.set_nonblocking(false);
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let result = signing.code(req.split_whitespace().nth(1).unwrap_or("")).map(|code| code.and_then(|c| signing.finish(&self.set.endpoints, key, &c)));
            let (title, line) = match &result {
                None => {
                    let _ = s.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
                    continue;
                }
                Some(Ok(_)) => ("Dropbox is connected", "You can close this tab and go back to LEMG Records."),
                Some(Err(_)) => ("Dropbox wasn't connected", "Go back to LEMG Records to see why, then try again."),
            };
            let page = format!("<!doctype html><meta charset=utf-8><title>LEMG Records</title><body style=\"font:16px -apple-system,sans-serif;background:#0a0a0b;color:#f7f7f8;display:grid;place-content:center;height:90vh;text-align:center\"><h1>{title}</h1><p>{line}</p>");
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            return Ok(result.unwrap()?);
        }
        bail!("Nobody pressed Allow in Dropbox, so I stopped waiting. Try connecting again.")
    }

    // ---- Dropping and sorting -----------------------------------------------

    fn drives(&self) -> Vec<Value> {
        let mut out: Vec<Value> = std::fs::read_dir(&self.set.settings.volumes)
            .into_iter()
            .flatten()
            .flatten()
            // The Mac's own disk shows up here as a link to "/".
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|(n, p)| !n.starts_with('.') && !n.starts_with("com.apple.") && !p.join("LEMG Records.app").exists())
            .map(|(name, path)| json!({"name": name, "path": path}))
            .collect();
        out.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
        out
    }

    fn scan(&self, paths: Vec<PathBuf>) -> Result<Value> {
        {
            let mut s = self.scan_state.lock().unwrap();
            if s.busy {
                bail!("I'm still looking through the last thing you dropped.");
            }
            *s = ScanState { busy: true, doing: "Finding recordings".into(), ..Default::default() };
        }
        self.scan_stop.store(false, Ordering::SeqCst);
        let mut on = |what: &str, done: usize, total: usize| {
            *self.scan_state.lock().unwrap() = ScanState { busy: true, doing: what.into(), done, total };
        };
        let found = scan(&paths, self.ffmpeg().as_ref(), &mut Progress { on: &mut on, stop: &self.scan_stop });
        *self.scan_state.lock().unwrap() = ScanState::default();
        let found = found?;
        let videos = found.files.iter().filter(|f| f.kind == Kind::Video).count();
        let out = json!({"videos": videos, "unreadable": found.unreadable, "had_ffmpeg": found.had_ffmpeg});
        *self.dest.lock().unwrap() = None;
        *self.existing.lock().unwrap() = None;
        *self.scanned.lock().unwrap() = Some(Arc::new(found));
        Ok(out)
    }

    fn scanned(&self) -> Result<Arc<Scan>> {
        self.scanned.lock().unwrap().clone().ok_or_else(|| anyhow!("Drop a show first."))
    }

    /// Adding to a show means knowing what it already holds.
    fn existing(&self, folder: &str) -> Result<Existing> {
        if let Some(e) = self.existing.lock().unwrap().clone().filter(|e| e.folder == folder) {
            return Ok(e);
        }
        let d = self.dest.lock().unwrap().clone().ok_or_else(|| anyhow!("Dropbox hasn't been checked yet."))?;
        let (client, _) = self.signed_in()?;
        let files = client.files_in(&format!("{}/{folder}", d.quarter_path()))?;
        let e = Existing { folder: folder.into(), files: files.into_iter().map(|f| f.rel).collect() };
        *self.existing.lock().unwrap() = Some(e.clone());
        Ok(e)
    }

    pub fn plan(&self, a: &Answers) -> Result<Plan> {
        let scan = self.scanned()?;
        let existing = match a.add_to.as_deref().filter(|f| !f.is_empty()) {
            Some(f) => Some(self.existing(f)?),
            None => None,
        };
        Ok(build(&scan, a, existing.as_ref()))
    }

    fn look_up(&self, p: &Plan) -> Result<(Client, Account, Destination)> {
        let (Some(start), Some(end)) = (p.start, p.end) else { bail!("I need the show's dates first.") };
        let (client, me) = self.signed_in()?;
        let d = client.find_destination(RECORDS_FOLDER, start, end, &p.client, &p.show)?;
        Ok((client, me, d))
    }

    fn destination(&self, a: &Answers) -> Result<Value> {
        // Ask about the show itself, not about the folder it might join.
        let p = build(&*self.scanned()?, &Answers { add_to: None, ..a.clone() }, None);
        let (client, _, d) = self.look_up(&p)?;
        let space = client.space_left().unwrap_or(None);
        *self.dest.lock().unwrap() = Some(d.clone());
        Ok(json!({"dest": d, "path": d.quarter_path(), "space_left": space}))
    }

    // ---- Uploading ----------------------------------------------------------

    /// Checks Dropbox once more first: a coworker may have started this same
    /// show a minute ago. If so nothing begins, and the screen asks.
    fn start(self: &Arc<Self>, a: &Answers) -> Result<Value> {
        self.only_copy()?;
        let scan = self.scanned()?;
        *self.existing.lock().unwrap() = None;
        let (_, me, dest) = self.look_up(&build(&scan, &Answers { add_to: None, ..a.clone() }, None))?;
        *self.dest.lock().unwrap() = Some(dest.clone());
        let add_to = a.add_to.as_deref();
        if add_to.is_none() && !dest.similar.is_empty() {
            return Ok(json!({"job": null, "similar": dest.similar}));
        }
        let add_to = add_to.filter(|f| !f.is_empty());
        let plan = self.plan(a)?;
        if add_to.is_none() && dest.similar.iter().any(|s| s.eq_ignore_ascii_case(&plan.folder)) {
            bail!("Dropbox already has a folder named {}. Add to that one, or give this show another name.", plan.folder);
        }
        let job = Job::new(&plan, &scan, &dest, &me, add_to)?;
        let already = self.jobs().into_iter().find(|j| {
            j.path == job.path && !matches!(j.state, JobState::Done) && j.files.iter().any(|f| job.files.iter().any(|g| g.source == f.source))
        });
        if let Some(j) = already {
            if j.state != JobState::Uploading {
                let _ = self.launch(j.clone());
            }
            return Ok(json!({"job": j.id, "similar": []}));
        }
        let id = job.id.clone();
        self.store.save(&job)?;
        self.launch(job)?;
        Ok(json!({"job": id, "similar": []}))
    }

    fn only_copy(&self) -> Result<()> {
        if self.lock.is_none() {
            bail!("LEMG Records is already open on this Mac. Use that window, or quit it first.");
        }
        Ok(())
    }

    fn launch(self: &Arc<Self>, job: Job) -> Result<()> {
        self.only_copy()?;
        let client = self.client()?;
        let mut all = self.running.lock().unwrap();
        if all.contains_key(&job.id) {
            return Ok(());
        }
        let run = Running::new(job.clone(), self.store.clone(), client, self.ffmpeg(), self.set.settings.clone());
        all.insert(job.id.clone(), run.clone());
        drop(all);
        self.stay_awake();
        let me = self.clone();
        std::thread::spawn(move || {
            run.run();
            me.running.lock().unwrap().remove(&job.id);
            me.stay_awake();
        });
        Ok(())
    }

    /// Whatever was uploading when the app closed carries on.
    pub fn resume_unfinished(self: &Arc<Self>) {
        for mut job in self.store.load_all() {
            if !matches!(job.state, JobState::Uploading | JobState::Checking) {
                continue;
            }
            if let Err(e) = self.launch(job.clone()) {
                if self.lock.is_some() {
                    job.state = JobState::NeedsYou;
                    job.message = Some(e.to_string());
                    let _ = self.store.save(&job);
                }
            }
        }
    }

    fn saved(&self, id: &str) -> Result<Job> {
        if self.running.lock().unwrap().contains_key(id) {
            bail!("That show is still uploading. Pause it first.");
        }
        self.store.load_all().into_iter().find(|j| j.id == id).ok_or_else(|| anyhow!("That show isn't in the list any more."))
    }

    /// Newest first.
    pub fn jobs(&self) -> Vec<Job> {
        let running = self.running.lock().unwrap().clone();
        let mut jobs = self.store.load_all();
        for j in &mut jobs {
            if let Some(r) = running.get(&j.id) {
                *j = r.snapshot();
            }
        }
        jobs.reverse();
        jobs
    }

    /// Made only when the person presses the button.
    fn link(&self, id: &str) -> Result<Value> {
        let mut job = self.saved(id)?;
        if job.state != JobState::Done {
            bail!("The show has to finish uploading before it has a link.");
        }
        let (client, _) = self.signed_in()?;
        let link = client.client_link(&job.path)?;
        job.link = Some(link.clone());
        self.store.save(&job)?;
        Ok(json!(link))
    }

    /// Puts the client link on the Mac's clipboard. `false` where that isn't possible.
    fn copy(&self, id: &str) -> Result<bool> {
        let Some(link) = self.saved(id)?.link else { bail!("There's no link yet.") };
        if !cfg!(target_os = "macos") {
            return Ok(false);
        }
        let mut p = Command::new("/usr/bin/pbcopy").stdin(Stdio::piped()).spawn()?;
        p.stdin.take().unwrap().write_all(link.url.as_bytes())?;
        Ok(p.wait()?.success())
    }

    /// Keeps the Mac from sleeping while anything uploads. Ends with the app.
    fn stay_awake(&self) {
        let busy = !self.running.lock().unwrap().is_empty();
        let mut slot = self.awake.lock().unwrap();
        if !busy {
            if let Some(mut c) = slot.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        } else if slot.is_none() && cfg!(target_os = "macos") {
            let pid = std::process::id().to_string();
            *slot = Command::new("/usr/bin/caffeinate").args(["-i", "-s", "-w", &pid]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok();
        }
    }
}

pub fn default_settings(dir: &Path) -> Settings {
    Settings::new(dir.join("copies"))
}
