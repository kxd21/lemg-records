//! Whole shows sent to a stand-in Dropbox that drops connections, forgets
//! sign-ins and has other people in it. Client and show names are invented.
mod common;
use common::*;
use show_drop::dropbox::{Destination, Error, SignIn, RECORDS_FOLDER};
use show_drop::job::{settle, FileState, Job, JobState, Running, Settings, Store};
use show_drop::plan::{build, Answers, Convert, Existing};
use show_drop::scan::Scan;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const MB: usize = 1 << 20;
const SHOW: &str = "20261119_Harbor Labs_Demo Day";
const HOME: &str = "/LEMG - Event Records/2026/Q4(OCT - DEC)/20261119_Harbor Labs_Demo Day";

/// One session: a program clip of `mb` and a small camera.
fn small_show(v: &Drive, mb: usize) -> Scan {
    v.bulk(&format!("{SHOW}/Opening/Opening - Program.mp4"), "2026-11-19 09:00", mb * MB, 1);
    v.bulk(&format!("{SHOW}/Opening/Opening - CAM 1.mp4"), "2026-11-19 09:00", MB, 2);
    scan_plain(&path_of(&v.at(SHOW)))
}

fn dest(m: &Mock, s: &Scan, a: &Answers) -> Destination {
    let p = build(s, a, None);
    m.client().find_destination(RECORDS_FOLDER, p.start.unwrap(), p.end.unwrap(), &p.client, &p.show).unwrap()
}

fn job(m: &Mock, s: &Scan, a: &Answers) -> Job {
    let p = build(s, a, None);
    assert!(p.ready, "{:#?}", p.questions);
    Job::new(&p, s, &dest(m, s, a), &m.client().sign_in().unwrap(), None).unwrap()
}

struct Mac {
    dir: tempfile::TempDir,
}

impl Mac {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().unwrap() }
    }
    fn store(&self) -> Store {
        Store::open(&self.dir.path().join("jobs")).unwrap()
    }
    fn settings(&self) -> Settings {
        Settings { piece: 4 * MB, at_once: 2, first_wait: Duration::from_millis(20), longest_wait: Duration::from_millis(100), ..Settings::new(self.dir.path().join("work")) }
    }
    fn ready(&self, m: &Mock, j: Job) -> Arc<Running> {
        self.with(m, j, self.settings())
    }
    fn with(&self, m: &Mock, j: Job, s: Settings) -> Arc<Running> {
        Running::new(j, self.store(), m.client(), show_drop::media::Ffmpeg::locate(&[]), s)
    }
    fn go(&self, m: &Mock, j: Job) -> Job {
        let r = self.ready(m, j);
        r.run();
        r.snapshot()
    }
}

fn wait_for(what: &str, f: impl Fn() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn all_match(m: &Mock, j: &Job) {
    for f in &j.files {
        let there = m.w().files[&format!("{}/{}", j.path, f.to).to_lowercase()].clone();
        assert_eq!(there.hash, content_hash(&std::fs::read(&f.source).unwrap()), "{}", f.to);
        assert_eq!(f.state, FileState::Verified);
    }
}

#[test]
fn drop_to_client_link() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 9);
    let before = v.fingerprint();
    let d = dest(&m, &s, &Answers::default());
    assert!(d.year_exists && !d.quarter_exists && d.similar.is_empty() && !d.personal);
    let done = mac.go(&m, job(&m, &s, &Answers::default()));
    assert_eq!((done.state, done.message.as_deref()), (JobState::Done, None));
    assert_eq!(m.w().tree(), [format!("{HOME}/01 Opening.mp4"), format!("{HOME}/Camera Angles/01 Opening/01 Opening - CAM 1.mp4")]);
    all_match(&m, &done);
    assert_eq!(v.fingerprint(), before, "the drive was only read");
    let link = m.client().client_link(&done.path).unwrap();
    assert!(link.anyone_can_open && !link.can_edit && !link.existing && link.url.starts_with("https://"));
    let again = m.client().client_link(&done.path).unwrap();
    assert!(again.existing);
    assert_eq!(again.url, link.url, "asking twice gives the same link");
    assert_eq!(m.w().links.len(), 1);
}

#[test]
fn a_shaky_connection_never_breaks_or_doubles_a_file() {
    for (call, nth) in [("files/upload_session/append_v2", 1), ("files/upload_session/finish", 0), ("files/upload_session/start", 0), ("files/create_folder_v2", 2), ("files/list_folder", 0)] {
        for fault in [Fault::CutBefore, Fault::CutAfter, Fault::Status(500), Fault::Status(503), Fault::Status(429)] {
            let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
            let s = small_show(&v, 9);
            let j = job(&m, &s, &Answers::default());
            m.w().faults.push((call.into(), nth, fault));
            let done = mac.go(&m, j);
            assert_eq!(done.state, JobState::Done, "{call} {fault:?}: {:?}", done.message);
            assert!(m.w().faults.is_empty(), "{call} {fault:?} never fired");
            all_match(&m, &done);
            assert_eq!(m.w().files.len(), 2);
        }
    }
}

#[test]
fn internet_goes_away_and_comes_back() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 30);
    let r = mac.ready(&m, job(&m, &s, &Answers::default()));
    let t = { let r = r.clone(); std::thread::spawn(move || r.run()) };
    wait_for("some bytes sent", || m.w().bytes_in > 4 * MB as u64);
    m.w().offline = true;
    wait_for("the app says so", || r.snapshot().message.is_some_and(|x| x.contains("Waiting for the internet")));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(r.snapshot().state, JobState::Uploading, "it waits, it doesn't give up");
    m.w().offline = false;
    t.join().unwrap();
    let done = r.snapshot();
    assert_eq!((done.state, done.message.as_deref()), (JobState::Done, None));
    all_match(&m, &done);
}

#[test]
fn quitting_mid_upload_picks_up_where_it_stopped() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 40);
    let set = Settings { at_once: 1, ..mac.settings() };
    let r = mac.with(&m, job(&m, &s, &Answers::default()), set.clone());
    let t = { let r = r.clone(); std::thread::spawn(move || r.run()) };
    wait_for("some bytes sent", || m.w().bytes_in > 13 * MB as u64);
    r.stop.store(true, Ordering::SeqCst);
    t.join().unwrap();
    assert_eq!(r.snapshot().state, JobState::Paused);
    drop(r);
    // A new launch knows only what is on disk.
    let saved = mac.store().load_all().pop().unwrap();
    let r = mac.with(&m, saved, set);
    r.run();
    all_match(&m, &r.snapshot());
    let size: u64 = r.snapshot().files.iter().map(|f| f.size).sum();
    assert_eq!(m.w().bytes_in, size, "nothing was sent twice");
}

/// The saved state is one piece behind what Dropbox has, as after a crash.
#[test]
fn a_crash_between_sending_and_saving() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 20);
    let mut j = job(&m, &s, &Answers::default());
    let (c, bytes) = (m.client(), std::fs::read(&j.files[0].source).unwrap());
    let id = c.upload_start().unwrap();
    c.upload_append(&id, 0, &bytes[..4 * MB]).unwrap();
    c.upload_append(&id, 4 * MB as u64, &bytes[4 * MB..8 * MB]).unwrap();
    j.files[0].state = FileState::Uploading;
    j.files[0].session = Some(id);
    j.files[0].sent = 4 * MB as u64;
    let done = mac.go(&m, j.clone());
    assert_eq!(done.state, JobState::Done);
    all_match(&m, &done);

    // And when Dropbox has forgotten the half-sent file altogether.
    let m = Mock::start();
    j.files[0].session = Some("gone".into());
    let done = mac.go(&m, j);
    assert_eq!(done.state, JobState::Done);
    all_match(&m, &done);
}

#[test]
fn access_runs_out_mid_file_and_renews_itself() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 30);
    let j = job(&m, &s, &Answers::default());
    let before = m.w().refreshes;
    m.w().expire_after = Some(4);
    let done = mac.go(&m, j);
    assert_eq!(done.state, JobState::Done);
    assert!(m.w().refreshes > before + 1);
    all_match(&m, &done);
}

#[test]
fn two_people_send_the_same_show_at_once() {
    let (v, m) = (Drive::new(), Mock::start());
    let s = small_show(&v, 20);
    let macs = [Mac::new(), Mac::new()];
    let jobs = [job(&m, &s, &Answers::default()), job(&m, &s, &Answers::default())];
    std::thread::scope(|t| {
        for (mac, j) in macs.iter().zip(jobs) {
            let m = &m;
            t.spawn(move || {
                let done = mac.go(m, j);
                assert_eq!(done.state, JobState::Done, "{:?}", done);
                all_match(m, &done);
            });
        }
    });
    assert_eq!(m.w().files.len(), 2, "one copy of each: {:?}", m.w().tree());
}

#[test]
fn a_different_file_with_the_same_name_is_never_replaced() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 5);
    let j = job(&m, &s, &Answers::default());
    m.w().put(&format!("{HOME}/01 Opening.mp4"), b"a coworker's edit");
    let theirs = content_hash(b"a coworker's edit");
    let done = mac.go(&m, j);
    assert_eq!(done.state, JobState::NeedsYou);
    assert_eq!(done.message.as_deref(), Some("1 recording didn't make it. The rest is in Dropbox and checked."));
    let id = done.files.iter().find(|f| f.state == FileState::Different).unwrap().id.clone();
    // Keep both.
    let mut both = done.clone();
    settle(&mut both, &id, true);
    let both = mac.go(&m, both);
    assert_eq!(both.state, JobState::Done);
    assert_eq!(m.w().files[&format!("{HOME}/01 opening.mp4").to_lowercase()].hash, theirs);
    assert!(m.w().tree().contains(&format!("{HOME}/01 Opening (2).mp4")));
    // Or leave it out.
    let mut out = done;
    settle(&mut out, &id, false);
    assert_eq!(mac.go(&m, out).state, JobState::Done);
}

#[test]
fn the_drive_is_unplugged_and_comes_back_under_another_name() {
    let (m, mac) = (Mock::start(), Mac::new());
    let v = Drive::new();
    v.bulk(&format!("Shuttle/{SHOW}/Opening/Opening - Program.mp4"), "2026-11-19 09:00", 40 * MB, 1);
    let s = scan_plain(&path_of(&v.at(&format!("Shuttle/{SHOW}"))));
    let set = Settings { volumes: v.dir.path().into(), ..mac.settings() };
    let r = mac.with(&m, job(&m, &s, &Answers::default()), set);
    let t = { let r = r.clone(); std::thread::spawn(move || r.run()) };
    wait_for("some bytes sent", || m.w().bytes_in > 4 * MB as u64);
    let away = tempfile::tempdir_in(v.dir.path().parent().unwrap()).unwrap();
    std::fs::rename(v.at("Shuttle"), away.path().join("x")).unwrap();
    wait_for("the app asks for the drive", || r.snapshot().message.is_some_and(|x| x.contains("Plug it back in")));
    std::fs::rename(away.path().join("x"), v.at("Shuttle 1")).unwrap();
    t.join().unwrap();
    let done = r.snapshot();
    assert_eq!((done.state, done.message.as_deref()), (JobState::Done, None));
    let sent = m.w().files.values().next().unwrap().hash.clone();
    assert_eq!(sent, content_hash(&std::fs::read(v.at(&format!("Shuttle 1/{SHOW}/Opening/Opening - Program.mp4"))).unwrap()));
}

#[test]
fn a_recording_that_vanishes_does_not_stop_the_others() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let s = small_show(&v, 5);
    let j = job(&m, &s, &Answers::default());
    std::fs::remove_file(v.at(&format!("{SHOW}/Opening/Opening - CAM 1.mp4"))).unwrap();
    let done = mac.go(&m, j);
    assert_eq!(done.state, JobState::NeedsYou);
    assert_eq!(done.verified(), 1);
    assert_eq!(m.w().files.len(), 1);
}

#[test]
fn problems_only_a_person_can_fix_say_what_to_do_and_then_carry_on() {
    type Break = fn(&mut World, bool);
    let cases: [(Break, &str); 3] = [
        (|w, on| w.full = on, "Dropbox is full"),
        (|w, on| w.signed_out = on, "Connect it again"),
        (|w, on| w.missing_scope = on.then(|| "files.content.write".into()), "files.content.write"),
    ];
    for (set, says) in cases {
        let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
        let s = small_show(&v, 5);
        let j = job(&m, &s, &Answers::default());
        let r = mac.ready(&m, j);
        set(&mut m.w(), true);
        r.run();
        let stuck = r.snapshot();
        assert_eq!(stuck.state, JobState::NeedsYou, "{says}");
        assert!(stuck.message.as_deref().unwrap().contains(says), "{:?}", stuck.message);
        set(&mut m.w(), false);
        let done = mac.go(&m, mac.store().load_all().pop().unwrap());
        assert_eq!(done.state, JobState::Done);
        all_match(&m, &done);
    }
}

#[test]
fn a_second_drive_joins_the_show_already_in_dropbox() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    mac.go(&m, job(&m, &small_show(&v, 2), &Answers::default()));
    let v2 = Drive::new();
    v2.bulk("Card B/Opening - CAM 2.mp4", "2026-11-19 09:00", MB, 9);
    v2.bulk("Card B/Closing - Program.mp4", "2026-11-19 15:00", MB, 8);
    let s = scan_plain(&path_of(&v2.at("Card B")));
    let a = Answers { client: Some("Harbor Labs".into()), show: Some("Demo Day".into()), ..Default::default() };
    let d = dest(&m, &s, &a);
    assert_eq!(d.similar, [SHOW], "the app notices the show is already there");
    let have = Existing { folder: SHOW.into(), files: m.client().files_in(HOME).unwrap().into_iter().map(|f| f.rel).collect() };
    let p = build(&s, &a, Some(&have));
    assert!(p.ready, "{:#?}", p.questions);
    let done = mac.go(&m, Job::new(&p, &s, &d, &m.client().sign_in().unwrap(), Some(SHOW)).unwrap());
    assert_eq!(done.state, JobState::Done);
    let mut want: Vec<String> = ["01 Opening.mp4", "02 Closing.mp4", "Camera Angles/01 Opening/01 Opening - CAM 1.mp4", "Camera Angles/01 Opening/01 Opening - CAM 2.mp4"].iter().map(|x| format!("{HOME}/{x}")).collect();
    want.sort();
    let mut got = m.w().tree();
    got.sort();
    assert_eq!(got, want);

    // Dropping the same drive twice sends nothing twice.
    let had = m.w().bytes_in;
    let have = Existing { folder: SHOW.into(), files: m.client().files_in(HOME).unwrap().into_iter().map(|f| f.rel).collect() };
    let p = build(&s, &a, Some(&have));
    let done = mac.go(&m, Job::new(&p, &s, &d, &m.client().sign_in().unwrap(), Some(SHOW)).unwrap());
    assert_eq!(done.state, JobState::Done);
    let w = m.w();
    assert_eq!((w.bytes_in, w.files.len()), (had, 4));
}

#[test]
fn accents_and_symbols_arrive_intact() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    v.bulk("20261119_Café Lumière_Año Nuevo 🎤/¿Qué sigue? - José & Zoë/Program.mp4", "2026-11-19 09:00", MB, 1);
    let s = scan_plain(&path_of(&v.at("20261119_Café Lumière_Año Nuevo 🎤")));
    let done = mac.go(&m, job(&m, &s, &Answers::default()));
    assert_eq!(done.state, JobState::Done);
    let t = m.w().tree();
    assert!(t[0].contains("20261119_Café Lumière_Año Nuevo 🎤/01 ¿Qué sigue - José & Zoë.mp4"), "{t:?}");
}

#[test]
fn links_that_cannot_be_made_explain_why() {
    let m = Mock::start();
    m.w().mkdir(HOME);
    m.w().team_only_links = true;
    let l = m.client().client_link(HOME).unwrap();
    assert!(!l.anyone_can_open, "the screen warns that a client can't use it");
    m.w().links.clear();
    m.w().team_only_links = false;
    m.w().missing_scope = Some("sharing.write".into());
    let c = m.client();
    assert_eq!(c.client_link(HOME).unwrap_err(), Error::Permission("sharing.write".into()));
}

#[test]
fn a_dropbox_without_the_records_folder_is_explained_and_nothing_is_made() {
    let m = Mock::start();
    m.w().no_team_folder = true;
    let day = "2026-11-19".parse().unwrap();
    let e = m.client().find_destination(RECORDS_FOLDER, day, day, "Harbor Labs", "Demo Day").unwrap_err().to_string();
    assert!(e.contains("can't see") && e.contains("LEMG account"), "{e}");
    assert_eq!(m.w().calls.get("files/create_folder_v2"), None);
}

#[test]
fn copies_for_clients_who_cannot_open_the_originals() {
    if !have_ffmpeg() {
        return;
    }
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    v.film_with(&format!("{SHOW}/Opening/Opening - Program.mov"), "2026-11-19 09:00", 2, "a", &["-c:v", "prores_ks"]);
    v.film(&format!("{SHOW}/Opening/Opening - CAM 1.mp4"), "2026-11-19 09:00", 2, "b");
    let s = scan(&path_of(&v.at(SHOW)));
    let before = v.fingerprint();
    let a = Answers { convert: Convert::HardToOpen, ..Default::default() };
    let done = mac.go(&m, job(&m, &s, &a));
    assert_eq!(done.state, JobState::Done, "{done:?}");
    assert_eq!(m.w().tree()[0], format!("{HOME}/01 Opening.mp4"));
    let cam = done.files.iter().find(|f| !f.convert).unwrap();
    assert_eq!(cam.hash, Some(content_hash(&std::fs::read(&cam.source).unwrap())), "the camera went up untouched");
    assert_eq!(v.fingerprint(), before);
    let left = |d: &Path| std::fs::read_dir(d).map(|d| d.count()).unwrap_or(0);
    assert_eq!(left(&mac.dir.path().join("work")), 0, "no copies left behind");
}

#[test]
fn signing_in_says_which_permissions_are_still_off() {
    let m = Mock::start();
    let s = SignIn::begin("test-key", "http://127.0.0.1:53682/oauth", &[1; 48]);
    let g = s.finish(&m.endpoints(), "test-key", "good").unwrap();
    assert_eq!(g.refresh_token, "refresh-me");
    assert_eq!(g.missing, ["sharing.read", "sharing.write"]);
    assert!(s.finish(&m.endpoints(), "test-key", "stale").is_err());
}

#[test]
fn a_show_never_lands_in_someone_elses_dropbox() {
    let (v, m, mac) = (Drive::new(), Mock::start(), Mac::new());
    let j = job(&m, &small_show(&v, 2), &Answers::default());
    m.w().email = Some("personal@example.com".into());
    let r = mac.ready(&m, j);
    r.run();
    let j = r.snapshot();
    assert_eq!(j.state, JobState::NeedsYou);
    assert!(j.message.as_deref().unwrap().contains("signed in as personal@example.com"), "{:?}", j.message);
    assert!(m.w().files.is_empty());
    assert_eq!(m.w().calls.get("files/create_folder_v2"), None);
}
