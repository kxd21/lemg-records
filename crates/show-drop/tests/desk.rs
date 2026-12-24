//! The same requests the screen makes, in the order a coworker makes them.
mod common;
use common::*;
use serde_json::{json, Value};
use show_drop::desk::{Desk, Setup, Vault};
use show_drop::job::Settings;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Keys(Arc<Mutex<Option<String>>>);
impl Vault for Keys {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, t: &str) -> anyhow::Result<()> {
        *self.0.lock().unwrap() = Some(t.into());
        Ok(())
    }
    fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

fn desk(m: &Mock, dir: &std::path::Path, key: &str, signed_in: bool, open: Box<dyn Fn(&str) -> anyhow::Result<()> + Send + Sync>) -> Arc<Desk> {
    let settings = Settings { piece: 4 << 20, first_wait: Duration::from_millis(20), longest_wait: Duration::from_millis(100), ..Settings::new(dir.join("copies")) };
    let vault = Box::new(Keys(Arc::new(Mutex::new(signed_in.then(|| "refresh-me".to_string())))));
    Desk::open(Setup { dir: dir.into(), endpoints: m.endpoints(), settings, vault, open_url: open, random: || [5; 48] }, key).unwrap()
}

fn plain(m: &Mock, dir: &std::path::Path) -> Arc<Desk> {
    desk(m, dir, "test-key", true, Box::new(|_| Ok(())))
}

fn finish(d: &Arc<Desk>) -> Value {
    let t = Instant::now();
    loop {
        let j = d.call("jobs", json!({})).unwrap()[0].clone();
        if !["uploading", "checking"].contains(&j["state"].as_str().unwrap()) && d.call("forget", json!({"id": "none"})).unwrap_err().contains("list") {
            return j;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "{j}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_coworker_connects_drops_a_show_and_gets_a_link() {
    let (m, v, dir) = (Mock::start(), Drive::new(), tempfile::tempdir().unwrap());
    // Not set up at all yet: says who does what, instead of an error code.
    let blank = tempfile::tempdir().unwrap();
    let e = desk(&m, blank.path(), "", false, Box::new(|_| Ok(()))).call("connect", json!({})).unwrap_err();
    assert!(e.contains("Dropbox app key once"), "{e}");

    // The "browser": presses Allow, as Dropbox would send it back.
    let allow = |url: &str| {
        let state = url.split("state=").nth(1).unwrap().to_string();
        std::thread::spawn(move || {
            reqwest::blocking::get("http://127.0.0.1:53682/favicon.ico").unwrap();
            let page = reqwest::blocking::get(format!("http://127.0.0.1:53682/oauth?code=good&state={state}")).unwrap().text().unwrap();
            assert!(page.contains("Dropbox is connected"));
        });
        Ok(())
    };
    let d = desk(&m, dir.path(), "test-key", false, Box::new(allow));
    assert_eq!(d.call("me", json!({})).unwrap()["connected"], false);
    let me = d.call("connect", json!({})).unwrap();
    assert_eq!((me["connected"].as_bool(), me["team"].as_bool()), (Some(true), Some(true)));
    assert!(me["problem"].as_str().unwrap().contains("sharing.write"), "{me}");

    let show = "20261119_Harbor Labs_Demo Day";
    v.bulk(&format!("{show}/Opening/Opening - Program.mp4"), "2026-11-19 09:00", 5 << 20, 1);
    assert_eq!(d.call("scan", json!({"paths": [v.at(show)]})).unwrap()["videos"], 1);
    let p = d.call("plan", json!({"answers": {}})).unwrap();
    assert_eq!(p["ready"], true);
    let at = d.call("destination", json!({"answers": {}})).unwrap();
    assert_eq!(at["path"], "/LEMG - Event Records/2026/Q4(OCT - DEC)");
    assert_eq!(at["space_left"], 4_999_999_000u64);
    let id = d.call("start", json!({"answers": {}})).unwrap()["job"].as_str().unwrap().to_string();
    let j = finish(&d);
    assert_eq!(j["state"], "done", "{j}");
    assert!(m.w().links.is_empty(), "no link until someone asks for one");
    let l = d.call("link", json!({"id": id})).unwrap();
    assert_eq!((l["anyone_can_open"].as_bool(), l["can_edit"].as_bool()), (Some(true), Some(false)));
    assert_eq!(d.call("jobs", json!({})).unwrap()[0]["link"]["url"], l["url"], "the link is still there next time");
    if cfg!(target_os = "macos") {
        assert_eq!(d.call("copy", json!({"id": id})).unwrap(), true);
        let held = std::process::Command::new("pbpaste").output().unwrap().stdout;
        assert_eq!(String::from_utf8(held).unwrap(), l["url"].as_str().unwrap());
    }
}

#[test]
fn a_show_a_coworker_already_started_is_asked_about_not_doubled() {
    let (m, v, dir) = (Mock::start(), Drive::new(), tempfile::tempdir().unwrap());
    let show = "20261119_Harbor Labs_Demo Day";
    v.bulk(&format!("{show}/Opening/Opening - Program.mp4"), "2026-11-19 09:00", 100, 1);
    let d = plain(&m, dir.path());
    d.call("scan", json!({"paths": [v.at(show)]})).unwrap();
    assert_eq!(d.call("destination", json!({"answers": {}})).unwrap()["dest"]["similar"], json!([]));
    // In between, a coworker begins.
    m.w().put(&format!("/LEMG - Event Records/2026/Q4(OCT - DEC)/{show}/01 Welcome.mp4"), b"theirs");
    let r = d.call("start", json!({"answers": {}})).unwrap();
    assert_eq!(r, json!({"job": null, "similar": [show]}));
    let e = d.call("start", json!({"answers": {"add_to": ""}})).unwrap_err();
    assert!(e.contains("another name"), "{e}");
    d.call("start", json!({"answers": {"add_to": show}})).unwrap();
    assert_eq!(finish(&d)["state"], "done");
    let t = m.w().tree();
    assert_eq!(t.len(), 2, "{t:?}");
    assert!(t.iter().any(|x| x.ends_with("02 Opening.mp4")), "numbered after what was there: {t:?}");
}

#[test]
fn closing_the_app_mid_upload_and_opening_it_again() {
    let (m, v, dir) = (Mock::start(), Drive::new(), tempfile::tempdir().unwrap());
    let show = "20261119_Harbor Labs_Demo Day";
    v.bulk(&format!("{show}/Opening/Opening - Program.mp4"), "2026-11-19 09:00", 5 << 20, 1);
    let d = plain(&m, dir.path());
    d.call("scan", json!({"paths": [v.at(show)]})).unwrap();
    m.w().faults.push(("files/upload_session/finish".into(), 0, Fault::Status(500)));
    let id = d.call("start", json!({"answers": {}})).unwrap()["job"].clone();
    // A second copy of the app must keep its hands off.
    let second = plain(&m, dir.path());
    second.resume_unfinished();
    assert!(second.call("start", json!({"answers": {}})).unwrap_err().contains("already open"));
    // "Quit": this process can't be killed, so put the record back as a kill leaves it.
    let _ = d.call("pause", json!({"id": id}));
    let j = finish(&d);
    let file = dir.path().join("shows").join(format!("{}.json", id.as_str().unwrap()));
    let mut left: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    left["state"] = json!("uploading");
    std::fs::write(&file, left.to_string()).unwrap();
    drop((d, second, j));
    std::thread::sleep(Duration::from_millis(100));
    let d = plain(&m, dir.path());
    d.resume_unfinished();
    assert_eq!(finish(&d)["state"], "done");
    assert_eq!(m.w().files.len(), 1);
}
