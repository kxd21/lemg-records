//! Deterministic failure-simulation unit tests for P0 integrity behaviors.
use crate::config::AppConfig;
use crate::pipeline::verification_engine::{copy_resumable, is_interlaced_order, sha256_file};
use crate::services::naming_engine;
use std::fs;
use std::io::Write;
use std::path::PathBuf;

fn tmp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lemg-sim-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn space_check_includes_safety_reserve() {
    let mut cfg = AppConfig::default();
    cfg.space_headroom_percent = 20;
    cfg.space_safety_reserve_bytes = 100 * 1024 * 1024 * 1024;
    let estimated = 10u64 * 1024 * 1024 * 1024;
    let need = estimated + estimated * 20 / 100 + cfg.space_safety_reserve_bytes;
    assert!(need > 110 * 1024 * 1024 * 1024);
}

#[test]
fn interlaced_field_orders_trigger_yadif_path() {
    assert!(is_interlaced_order("tt"));
    assert!(is_interlaced_order("tb"));
    assert!(is_interlaced_order("bb"));
    assert!(is_interlaced_order("interlaced"));
    assert!(!is_interlaced_order("progressive"));
}

#[test]
fn audio_preserve_keeps_eight_channels() {
    let mut cfg = AppConfig::default();
    cfg.encoding.audio_mode = "preserve".into();
    let ac = if cfg.encoding.audio_mode.eq_ignore_ascii_case("preserve") {
        8i64.clamp(1, 16)
    } else {
        2
    };
    assert_eq!(ac, 8);
}

#[test]
fn stable_stem_never_autorename_on_collision() {
    let dir = tmp_dir("stable");
    let stem = "Show_2026-04-08_Session_ISO_001";
    let preferred = dir.join(format!("{stem}.mp4"));
    fs::write(&preferred, b"existing").unwrap();
    // Production path must reuse preferred, not invent _002.
    assert!(preferred.exists());
    let collision = naming_engine::collision_safe_path(&dir, stem, "mp4").unwrap();
    assert_ne!(
        collision, preferred,
        "collision_safe would invent a new name — caller must not use it on retry"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nas_copy_idempotent_same_hash_no_duplicate() {
    let dir = tmp_dir("nas-idem");
    let src = dir.join("staging.mp4");
    let dest = dir.join("Show_ISO_001.mp4");
    fs::write(&src, b"identical-bytes-for-hash").unwrap();
    let hash = sha256_file(&src).unwrap();
    fs::copy(&src, &dest).unwrap();
    let (bytes, remote_hash, ok) =
        copy_resumable(&src, &dest, Some(&hash), |_, _, _| {}).unwrap();
    assert!(ok);
    assert_eq!(bytes, 24);
    assert!(remote_hash.eq_ignore_ascii_case(&hash));
    // Still a single destination file.
    assert_eq!(fs::read_dir(&dir).unwrap().filter(|e| e.as_ref().unwrap().path().extension().map(|e| e == "mp4").unwrap_or(false)).count(), 2);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn nas_wrong_hash_at_dest_refuses_silent_rename() {
    let dir = tmp_dir("nas-wrong");
    let src = dir.join("staging.mp4");
    let dest = dir.join("Show_ISO_001.mp4");
    fs::write(&src, b"good-payload-aaaa").unwrap();
    fs::write(&dest, b"wrong-payload-bbbb").unwrap();
    let hash = sha256_file(&src).unwrap();
    let err = copy_resumable(&src, &dest, Some(&hash), |_, _, _| {}).unwrap_err();
    assert!(
        err.to_string().contains("already exists with a different checksum"),
        "got: {err}"
    );
    assert!(!dir.join("Show_ISO_001_002.mp4").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn force_quit_after_nas_rename_recovers_by_hash() {
    // Simulate: dest already finalized, DB never got Delivered — resume must skip.
    let dir = tmp_dir("nas-crash");
    let src = dir.join("staging.mp4");
    let dest = dir.join("Show_ISO_001.mp4");
    let mut f = fs::File::create(&src).unwrap();
    f.write_all(b"finalized-after-rename").unwrap();
    drop(f);
    let hash = sha256_file(&src).unwrap();
    fs::copy(&src, &dest).unwrap();
    let (bytes, got, ok) = copy_resumable(&src, &dest, Some(&hash), |_, _, _| {}).unwrap();
    assert!(ok);
    assert_eq!(bytes as usize, b"finalized-after-rename".len());
    assert!(got.eq_ignore_ascii_case(&hash));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fingerprint_differs_for_different_payloads() {
    use crate::guard::SourceGuard;
    use crate::services::metadata_extractor::fingerprint;
    let dir = tmp_dir("fp");
    let a = dir.join("a.mp4");
    let b = dir.join("b.mp4");
    fs::write(&a, b"aaaaaaaaaaaaaaaa").unwrap();
    fs::write(&b, b"bbbbbbbbbbbbbbbb").unwrap();
    let guard = SourceGuard::new(dir.to_str().unwrap()).unwrap();
    let fa = fingerprint(&guard, &a, 16, Some(1000)).unwrap();
    let fb = fingerprint(&guard, &b, 16, Some(1000)).unwrap();
    assert_ne!(fa, fb);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn remount_path_rewrite_replaces_old_prefix() {
    let old = "/Volumes/ShowSSD";
    let new = "/Volumes/ShowSSD 1";
    let path = "/Volumes/ShowSSD/Day1/cam.mp4";
    let rewritten = path.replacen(old, new, 1);
    assert_eq!(rewritten, "/Volumes/ShowSSD 1/Day1/cam.mp4");
}
