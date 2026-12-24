//! One show on its way to Dropbox. Progress is written to disk after every
//! piece, so a quit, crash, sleep, lost connection or unplugged drive costs at
//! most the piece that was in flight.
use crate::dropbox::{correct_offset, Account, Client, Destination, Error, Link, RemoteFile};
use crate::hash::{hash_file, ContentHasher};
use crate::media::Ffmpeg;
use crate::plan::Plan;
use crate::scan::Scan;
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Waiting,
    Converting,
    Uploading,
    /// In Dropbox, and its contents match the recording exactly.
    Verified,
    /// Dropbox has a different file with this name. Nothing was replaced.
    Different,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Uploading,
    Checking,
    Done,
    Paused,
    /// A person has to do something; `message` says what.
    NeedsYou,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobFile {
    pub id: String,
    pub source: PathBuf,
    pub from: String,
    pub to: String,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    pub convert: bool,
    pub state: FileState,
    pub sent: u64,
    pub session: Option<String>,
    pub hash: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub created: DateTime<Utc>,
    pub finished: Option<DateTime<Utc>>,
    pub client: String,
    pub show: String,
    pub folder: String,
    /// Full Dropbox path of the show folder.
    pub path: String,
    /// Folders to make on the way there, outermost first.
    pub make: Vec<String>,
    pub adding: bool,
    /// Who started it, and which team space it belongs in.
    #[serde(default)]
    pub account: Account,
    pub files: Vec<JobFile>,
    pub state: JobState,
    pub message: Option<String>,
    pub link: Option<Link>,
    #[serde(default)]
    pub bytes_per_sec: f64,
}

impl Job {
    pub fn new(plan: &Plan, scan: &Scan, dest: &Destination, account: &Account, add_to: Option<&str>) -> Result<Self> {
        if !plan.ready {
            bail!("There are still questions to answer about this show.");
        }
        let created = Utc::now();
        let quarter = dest.quarter_path();
        let folder = add_to.unwrap_or(&plan.folder).to_string();
        let files = plan
            .all_files()
            .map(|f| {
                let found = scan.files.iter().find(|x| x.id == f.id).context("a planned file is missing from the scan")?;
                Ok(JobFile {
                    id: f.id.clone(),
                    source: found.path.clone(),
                    modified: found.modified,
                    from: f.from.clone(),
                    to: f.to.clone(),
                    size: f.size,
                    convert: f.convert,
                    state: FileState::Waiting,
                    sent: 0,
                    session: None,
                    hash: None,
                    error: None,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            id: format!("{}-{:03}", created.format("%Y%m%d%H%M%S"), created.timestamp_subsec_millis()),
            created,
            finished: None,
            client: plan.client.clone(),
            show: plan.show.clone(),
            path: format!("{quarter}/{folder}"),
            make: vec![format!("{}/{}", dest.records, dest.year), quarter.clone(), format!("{quarter}/{folder}")],
            folder,
            adding: add_to.is_some(),
            account: account.clone(),
            files,
            state: JobState::Uploading,
            message: None,
            link: None,
            bytes_per_sec: 0.0,
        })
    }

    pub fn open_problems(&self) -> usize {
        self.files.iter().filter(|f| matches!(f.state, FileState::Failed | FileState::Different)).count()
    }

    pub fn verified(&self) -> usize {
        self.files.iter().filter(|f| f.state == FileState::Verified).count()
    }
}

/// Where jobs live between launches.
#[derive(Clone)]
pub struct Store {
    pub dir: PathBuf,
}

impl Store {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        Ok(Self { dir: dir.to_path_buf() })
    }

    pub fn save(&self, job: &Job) -> Result<()> {
        let path = self.dir.join(format!("{}.json", job.id));
        let tmp = path.with_extension("tmp");
        let mut f = File::create(&tmp)?;
        f.write_all(&serde_json::to_vec(job)?)?;
        f.sync_data()?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    /// Drops the record of a show. The recordings themselves aren't touched.
    pub fn forget(&self, job: &Job) -> Result<()> {
        Ok(std::fs::remove_file(self.dir.join(format!("{}.json", job.id)))?)
    }

    pub fn load_all(&self) -> Vec<Job> {
        let mut jobs: Vec<Job> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| {
                let text = std::fs::read(e.path()).ok()?;
                serde_json::from_slice(&text).map_err(|err| log::warn!("skipping {}: {err}", e.path().display())).ok()
            })
            .collect();
        jobs.sort_by_key(|j| j.created);
        jobs
    }
}

#[derive(Clone)]
pub struct Settings {
    /// Multiple of 4 MB.
    pub piece: usize,
    pub at_once: usize,
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// Where 1080p copies are made. Must not be on the dropped drive.
    pub work: PathBuf,
    /// `/Volumes` on a Mac: a drive can come back under another name.
    pub volumes: PathBuf,
}

impl Settings {
    pub fn new(work: PathBuf) -> Self {
        Self {
            piece: 16 << 20,
            at_once: 3,
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(60),
            work,
            volumes: PathBuf::from("/Volumes"),
        }
    }
}

pub struct Running {
    pub job: Mutex<Job>,
    pub stop: AtomicBool,
    store: Store,
    client: Client,
    ffmpeg: Option<Ffmpeg>,
    set: Settings,
    speed: Mutex<(Instant, u64)>,
}

enum Halt {
    /// Pause button or quit.
    Stop,
    /// Applies to the whole show: signed out, Dropbox full.
    Everyone(String),
    /// Applies to this file; the rest carries on.
    File(FileState, String),
}

impl From<Error> for Halt {
    fn from(e: Error) -> Self {
        match e {
            Error::SignedOut | Error::Permission(_) => Halt::Everyone(e.to_string()),
            e if e.no_space() => Halt::Everyone("LEMG's Dropbox is full. Make room, then press Try again and it picks up where it stopped.".into()),
            e if e.has("no_write_permission") => Halt::Everyone("Your Dropbox account can look at this folder but not add to it. Ask whoever runs LEMG's Dropbox for edit access.".into()),
            e => Halt::File(FileState::Failed, e.to_string()),
        }
    }
}

impl Running {
    pub fn new(job: Job, store: Store, client: Client, ffmpeg: Option<Ffmpeg>, set: Settings) -> Arc<Self> {
        Arc::new(Self {
            job: Mutex::new(job),
            stop: AtomicBool::new(false),
            store,
            client,
            ffmpeg,
            set,
            speed: Mutex::new((Instant::now(), 0)),
        })
    }

    pub fn snapshot(&self) -> Job {
        self.job.lock().unwrap().clone()
    }

    fn edit<T>(&self, f: impl FnOnce(&mut Job) -> T) -> T {
        let mut job = self.job.lock().unwrap();
        let out = f(&mut job);
        if let Err(e) = self.store.save(&job) {
            log::error!("could not save progress: {e}");
        }
        out
    }

    fn file<T>(&self, i: usize, f: impl FnOnce(&mut JobFile) -> T) -> T {
        self.edit(|j| f(&mut j.files[i]))
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    fn nap(&self, d: Duration) {
        let until = Instant::now() + d;
        while Instant::now() < until && !self.stopped() {
            std::thread::sleep(Duration::from_millis(50).min(d));
        }
    }

    fn say(&self, message: Option<&str>) {
        let mut j = self.job.lock().unwrap();
        if j.message.as_deref() != message {
            j.message = message.map(str::to_string);
        }
    }

    /// Keep trying through anything that passes by itself, for as long as it takes.
    fn patiently<T>(&self, call: impl FnMut() -> std::result::Result<T, Error>) -> std::result::Result<T, Halt> {
        self.keep_trying(call)?.map_err(Halt::from)
    }

    /// As above, but hands back Dropbox's refusal for the caller to read.
    fn keep_trying<T>(&self, mut call: impl FnMut() -> std::result::Result<T, Error>) -> std::result::Result<std::result::Result<T, Error>, Halt> {
        let mut wait = self.set.first_wait;
        let mut told = false;
        loop {
            if self.stopped() {
                return Err(Halt::Stop);
            }
            match call() {
                Err(e) if e.is_temporary() => {
                    log::info!("will try again: {e:?}");
                    if matches!(e, Error::Network(_) | Error::Server(_)) {
                        self.say(Some(if matches!(e, Error::Network(_)) {
                            "Waiting for the internet. It carries on by itself."
                        } else {
                            "Dropbox is having trouble. It carries on by itself."
                        }));
                        told = true;
                    }
                    self.nap(if let Error::Busy(s) = e { Duration::from_secs(s).min(self.set.longest_wait).max(wait) } else { wait });
                    wait = (wait * 2).min(self.set.longest_wait);
                }
                other => {
                    if told {
                        self.say(None);
                    }
                    return Ok(other);
                }
            }
        }
    }

    /// Runs until the show is verified, paused, or needs a person.
    pub fn run(self: &Arc<Self>) {
        self.edit(|j| {
            j.state = JobState::Uploading;
            j.message = None;
            for f in &mut j.files {
                if matches!(f.state, FileState::Failed | FileState::Different | FileState::Uploading | FileState::Converting) {
                    f.state = FileState::Waiting;
                    f.error = None;
                }
            }
        });
        let end = self.go();
        let _ = std::fs::remove_dir(self.work_dir());
        self.edit(|j| {
            j.bytes_per_sec = 0.0;
            match end {
                Ok(()) if j.open_problems() == 0 => {
                    j.state = JobState::Done;
                    j.finished = Some(Utc::now());
                    j.message = None;
                }
                Ok(()) => {
                    j.state = JobState::NeedsYou;
                    let n = j.open_problems();
                    j.message = Some(format!("{n} recording{} didn't make it. The rest {} in Dropbox and checked.", if n == 1 { "" } else { "s" }, if j.verified() == 1 { "is" } else { "are" }));
                }
                Err(Halt::Stop) => {
                    j.state = JobState::Paused;
                    j.message = None;
                }
                Err(Halt::Everyone(m)) | Err(Halt::File(_, m)) => {
                    j.state = JobState::NeedsYou;
                    j.message = Some(m);
                }
            }
        });
    }

    fn go(self: &Arc<Self>) -> std::result::Result<(), Halt> {
        let me = self.patiently(|| self.client.sign_in())?;
        let job = self.snapshot();
        let same_team = me.team_space.is_some() && me.team_space == job.account.team_space;
        if !same_team && me.email != job.account.email {
            return Err(Halt::Everyone(format!("{} started this upload, and Dropbox is now signed in as {}. Connect the first account again to carry on.", job.account.email, me.email)));
        }
        for folder in job.make {
            self.patiently(|| self.client.make_folder(&folder)).map_err(|h| match h {
                Halt::File(_, m) => Halt::Everyone(format!("I couldn't make the folder {folder}. {m}")),
                h => h,
            })?;
        }
        let halt: Mutex<Option<Halt>> = Mutex::new(None);
        let next = Mutex::new(0usize);
        let total = self.job.lock().unwrap().files.len();
        std::thread::scope(|s| {
            for _ in 0..self.set.at_once.clamp(1, total.max(1)) {
                s.spawn(|| loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    if i >= total || halt.lock().unwrap().is_some() {
                        return;
                    }
                    if self.job.lock().unwrap().files[i].state != FileState::Waiting {
                        continue;
                    }
                    match self.one(i, &halt) {
                        Ok(hash) => self.file(i, |f| {
                            f.state = FileState::Verified;
                            f.sent = f.size;
                            f.hash = Some(hash);
                            f.session = None;
                            f.error = None;
                        }),
                        Err(Halt::File(state, why)) => self.file(i, |f| {
                            f.state = state;
                            f.error = Some(why);
                            f.session = None;
                            f.sent = 0;
                        }),
                        Err(h) => {
                            self.file(i, |f| f.state = FileState::Waiting);
                            halt.lock().unwrap().get_or_insert(h);
                            return;
                        }
                    }
                });
            }
        });
        if let Some(h) = halt.into_inner().unwrap() {
            return Err(h);
        }
        if self.stopped() {
            return Err(Halt::Stop);
        }
        self.final_check()
    }

    /// Read the whole folder back and compare every recording once more.
    fn final_check(&self) -> std::result::Result<(), Halt> {
        self.edit(|j| j.state = JobState::Checking);
        let path = self.snapshot().path;
        let there: HashMap<String, RemoteFile> =
            self.patiently(|| self.client.files_in(&path))?.into_iter().map(|f| (f.rel.to_lowercase(), f)).collect();
        let mut missing = Vec::new();
        for f in self.snapshot().files.iter().filter(|f| f.state == FileState::Verified) {
            if there.get(&f.to.to_lowercase()).is_some_and(|r| Some(&r.hash) == f.hash.as_ref()) {
                continue;
            }
            // Listings can lag a moment behind, so ask about this one directly.
            let direct = self.patiently(|| self.client.file(&format!("{path}/{}", f.to)))?;
            if direct.map(|r| r.hash) != f.hash {
                missing.push(f.id.clone());
            }
        }
        self.edit(|j| {
            for f in j.files.iter_mut() {
                if missing.contains(&f.id) {
                    f.state = FileState::Failed;
                    f.sent = 0;
                    f.error = Some("It was uploaded, but it isn't in Dropbox any more. Someone may have moved or renamed it.".into());
                }
            }
        });
        Ok(())
    }

    fn work_dir(&self) -> PathBuf {
        self.set.work.join(&self.job.lock().unwrap().id)
    }

    /// The recording's current location, waiting for its drive if need be.
    fn locate(&self, f: &JobFile, halt: &Mutex<Option<Halt>>) -> std::result::Result<PathBuf, Halt> {
        let mut told = false;
        loop {
            if self.stopped() || halt.lock().unwrap().is_some() {
                return Err(Halt::Stop);
            }
            if let Some(p) = find_again(&f.source, f.size, &self.set.volumes) {
                if told {
                    self.say(None);
                }
                return Ok(p);
            }
            if drive_present(&f.source, &self.set.volumes) {
                return Err(Halt::File(FileState::Failed, "The recording isn't on the drive any more, or it has changed.".into()));
            }
            self.say(Some("The drive isn't connected. Plug it back in and it carries on by itself."));
            told = true;
            self.nap(self.set.first_wait * 2);
        }
    }

    fn one(&self, i: usize, halt: &Mutex<Option<Halt>>) -> std::result::Result<String, Halt> {
        let f = self.job.lock().unwrap().files[i].clone();
        if !f.convert {
            return self.upload(i, halt, None);
        }
        let Some(ff) = &self.ffmpeg else {
            return Err(Halt::File(FileState::Failed, "Making a 1080p copy needs FFmpeg, and it isn't on this Mac.".into()));
        };
        let src = self.locate(&f, halt)?;
        let dir = self.work_dir();
        if on_same_drive(&dir, &src, &self.set.volumes) {
            return Err(Halt::File(FileState::Failed, "The 1080p copy would land on the show's own drive, so I didn't make it.".into()));
        }
        let copy = dir.join(format!("{}.mp4", f.id));
        // A finished copy from before a restart is kept so its upload can resume.
        if f.session.is_none() || !copy.exists() {
            self.file(i, |f| {
                f.state = FileState::Converting;
                f.session = None;
                f.sent = 0;
            });
            std::fs::create_dir_all(&dir).map_err(|e| Halt::Everyone(format!("There's no room to make 1080p copies on this Mac ({e})")))?;
            if let Err(e) = ff.to_1080p(&src, &copy, &self.stop) {
                let _ = std::fs::remove_file(&copy);
                return Err(if self.stopped() { Halt::Stop } else { Halt::File(FileState::Failed, format!("{e:#}")) });
            }
        }
        let out = self.upload(i, halt, Some(&copy));
        if !matches!(out, Err(Halt::Stop) | Err(Halt::Everyone(_))) {
            let _ = std::fs::remove_file(&copy);
        }
        out
    }

    fn upload(&self, i: usize, halt: &Mutex<Option<Halt>>, copy: Option<&Path>) -> std::result::Result<String, Halt> {
        for attempt in 0..3 {
            match self.upload_once(i, halt, copy)? {
                Some(hash) => return Ok(hash),
                None => {
                    log::warn!("starting file {i} over (attempt {attempt})");
                    self.file(i, |f| {
                        f.session = None;
                        f.sent = 0;
                    });
                }
            }
        }
        Err(Halt::File(FileState::Failed, "What arrived in Dropbox didn't match the recording, three times over. The drive or cable may be failing.".into()))
    }

    /// `Ok(None)` means start this file again from the beginning.
    fn upload_once(&self, i: usize, halt: &Mutex<Option<Halt>>, copy: Option<&Path>) -> std::result::Result<Option<String>, Halt> {
        let f = self.job.lock().unwrap().files[i].clone();
        let path = format!("{}/{}", self.job.lock().unwrap().path, f.to);
        let place = |me: &Self| match copy {
            Some(c) => Ok(c.to_path_buf()),
            None => me.locate(&f, halt),
        };
        let mut src = place(self)?;
        let size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(f.size);
        self.file(i, |x| {
            x.state = FileState::Uploading;
            x.size = size;
        });

        if f.session.is_none() {
            if let Some(there) = self.patiently(|| self.client.file(&path))? {
                return self.compare(&src, size, &there).map(Some);
            }
        }
        let session = match &f.session {
            Some(s) => s.clone(),
            None => {
                let s = self.patiently(|| self.client.upload_start())?;
                self.file(i, |x| x.session = Some(s.clone()));
                s
            }
        };
        let mut offset = if f.session.is_some() { f.sent.min(size) } else { 0 };
        let mut hasher = ContentHasher::default();
        let mut buf = vec![0u8; self.set.piece];
        loop {
            while offset < size {
                if self.stopped() || halt.lock().unwrap().is_some() {
                    return Err(Halt::Stop);
                }
                let n = match read_piece(&src, offset, size, &mut buf, &mut hasher) {
                    Ok(n) => n,
                    Err(e) => {
                        log::warn!("read failed: {e}");
                        self.nap(self.set.first_wait);
                        let again = place(self)?;
                        if again == src && retry_read(&src, offset).is_err() {
                            return Err(Halt::File(FileState::Failed, format!("The drive couldn't read this recording ({e})")));
                        }
                        src = again;
                        continue;
                    }
                };
                match self.keep_trying(|| self.client.upload_append(&session, offset, &buf[..n]))? {
                    Ok(()) => offset += n as u64,
                    // An answer got lost: Dropbox says where it really is.
                    Err(e) => match correct_offset(&e) {
                        Some(at) if at <= size => offset = at,
                        Some(_) => return Ok(None),
                        None if e.has("not_found") || e.has("closed") => return Ok(None),
                        None => return Err(e.into()),
                    },
                }
                self.progress(i, offset);
            }
            if hasher.bytes() != size {
                // Only after Dropbox turned out to be ahead of us.
                if feed_to(&src, size, &mut hasher).is_err() {
                    src = place(self)?;
                    hasher = ContentHasher::default();
                    continue;
                }
            }
            break;
        }
        let hash = hasher.finish();
        let modified = f.modified.map(|m| m.format("%Y-%m-%dT%H:%M:%SZ").to_string());
        let mut wait = self.set.first_wait;
        loop {
            if self.stopped() {
                return Err(Halt::Stop);
            }
            match self.client.upload_finish(&session, offset, &path, modified.clone()) {
                Ok(r) if r.hash == hash => return Ok(Some(hash)),
                Ok(_) => return Err(Halt::File(FileState::Different, "The copy in Dropbox doesn't match the recording. Delete that copy in Dropbox, then try again.".into())),
                Err(e) if e.no_space() || matches!(e, Error::SignedOut | Error::Permission(_)) || e.has("no_write_permission") => return Err(e.into()),
                Err(e) => {
                    // The answer may have been lost after Dropbox saved the file,
                    // or a coworker saved the same recording first.
                    if let Some(there) = self.patiently(|| self.client.file(&path))? {
                        if there.hash == hash {
                            return Ok(Some(hash));
                        }
                        return Err(different());
                    }
                    if !e.is_temporary() {
                        log::warn!("finish refused: {e:?}");
                        return Ok(None);
                    }
                    self.nap(wait);
                    wait = (wait * 2).min(self.set.longest_wait);
                }
            }
        }
    }

    fn compare(&self, src: &Path, size: u64, there: &RemoteFile) -> std::result::Result<String, Halt> {
        if there.size == size {
            let mine = hash_file(src).map_err(|e| Halt::File(FileState::Failed, format!("The drive couldn't read this recording ({e})")))?;
            if mine == there.hash {
                return Ok(mine);
            }
        }
        Err(different())
    }

    fn progress(&self, i: usize, sent: u64) {
        let mut speed = self.speed.lock().unwrap();
        self.edit(|j| {
            speed.1 += sent.saturating_sub(j.files[i].sent);
            j.files[i].sent = sent;
            let t = speed.0.elapsed().as_secs_f64();
            if t >= 2.0 {
                let now = speed.1 as f64 / t;
                j.bytes_per_sec = if j.bytes_per_sec > 0.0 { j.bytes_per_sec * 0.7 + now * 0.3 } else { now };
                *speed = (Instant::now(), 0);
            }
        });
    }
}

fn different() -> Halt {
    Halt::File(FileState::Different, "Dropbox already has a different file with this name. I didn't replace it.".into())
}

/// Answer for a file that is `Different`: keep both, or leave this one out.
pub fn settle(job: &mut Job, file: &str, keep_both: bool) {
    let taken: Vec<String> = job.files.iter().map(|f| f.to.to_lowercase()).collect();
    let Some(f) = job.files.iter_mut().find(|f| f.id == file) else { return };
    f.error = None;
    f.session = None;
    f.sent = 0;
    if !keep_both {
        f.state = FileState::Skipped;
        return;
    }
    let (base, ext) = f.to.rsplit_once('.').map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or((f.to.clone(), String::new()));
    let (stem, from) = match base.rsplit_once(" (").and_then(|(s, n)| Some((s.to_string(), n.strip_suffix(')')?.parse::<u32>().ok()?))) {
        Some((s, n)) => (s, n + 1),
        None => (base, 2),
    };
    f.to = (from..).map(|n| format!("{stem} ({n}).{ext}")).find(|t| !taken.contains(&t.to_lowercase())).unwrap();
    f.state = FileState::Waiting;
}

/// Reads the piece at `offset` and feeds the hash everything it hasn't seen.
fn read_piece(src: &Path, offset: u64, size: u64, buf: &mut [u8], hasher: &mut ContentHasher) -> std::io::Result<usize> {
    if hasher.bytes() < offset {
        feed_to(src, offset, hasher)?;
    }
    let n = (size - offset).min(buf.len() as u64) as usize;
    let mut file = File::open(src)?;
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(&mut buf[..n])?;
    let seen = (hasher.bytes() - offset) as usize;
    if seen < n {
        hasher.update(&buf[seen..n]);
    }
    Ok(n)
}

fn feed_to(src: &Path, upto: u64, hasher: &mut ContentHasher) -> std::io::Result<()> {
    let mut file = File::open(src)?;
    file.seek(SeekFrom::Start(hasher.bytes()))?;
    let mut buf = vec![0u8; crate::hash::BLOCK];
    while hasher.bytes() < upto {
        let n = (upto - hasher.bytes()).min(buf.len() as u64) as usize;
        file.read_exact(&mut buf[..n])?;
        hasher.update(&buf[..n]);
    }
    Ok(())
}

fn retry_read(src: &Path, at: u64) -> std::io::Result<()> {
    let mut f = File::open(src)?;
    f.seek(SeekFrom::Start(at))?;
    f.read_exact(&mut [0u8; 1])
}

fn split_volume<'a>(p: &'a Path, volumes: &Path) -> Option<(String, &'a Path)> {
    let rest = p.strip_prefix(volumes).ok()?;
    let name = rest.components().next()?.as_os_str();
    Some((name.to_string_lossy().into_owned(), rest.strip_prefix(name).ok()?))
}

fn fits(p: &Path, size: u64) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == size)
}

/// A replugged drive can come back as "NAME 1".
fn find_again(p: &Path, size: u64, volumes: &Path) -> Option<PathBuf> {
    if fits(p, size) {
        return Some(p.to_path_buf());
    }
    let (name, rest) = split_volume(p, volumes)?;
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end();
    std::fs::read_dir(volumes)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.trim_end_matches(|c: char| c.is_ascii_digit()).trim_end() == base
        })
        .map(|e| e.path().join(rest))
        .find(|q| fits(q, size))
}

fn drive_present(p: &Path, volumes: &Path) -> bool {
    match split_volume(p, volumes) {
        Some((name, _)) => volumes.join(name).read_dir().is_ok_and(|mut d| d.next().is_some()),
        None => p.parent().is_some_and(Path::exists),
    }
}

fn on_same_drive(work: &Path, src: &Path, volumes: &Path) -> bool {
    match (split_volume(work, volumes), split_volume(src, volumes)) {
        (Some((a, _)), Some((b, _))) => a == b,
        _ => src.parent().is_some_and(|p| work.starts_with(p)),
    }
}
