//! Live NAS transfer smoke test using production delivery code.
//! Run: `cargo run --example test_transfer --manifest-path src-tauri/Cargo.toml`
use lemg_records_lib::config::AppConfig;
use lemg_records_lib::delivery::nas;
use lemg_records_lib::pipeline::verification_engine::sha256_file;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() -> anyhow::Result<()> {
    let config_path = dirs_config();
    let mut config = AppConfig::load(&config_path);
    if config.nas_root.trim().is_empty() {
        anyhow::bail!("nas_root empty in {}", config_path.display());
    }

    println!("=== LEMG Records transfer test ===");
    println!("config: {}", config_path.display());
    println!("nas_root: {}", config.nas_root);

    let probe = nas::probe(&config.nas_root);
    println!(
        "NAS probe: available={} writable={} free={:?} msg={}",
        probe.available, probe.writable, probe.free_bytes, probe.message
    );
    if !probe.available || !probe.writable {
        anyhow::bail!("NAS not ready for transfer test");
    }

    // Path rendering check (catches unreplaced {quarter}/{session}).
    let dest_check = nas::nas_destination(
        &config,
        "LEMG Transfer Test",
        "2026-04-08",
        "Closing Session",
        "ISO",
        "LEMG_Records_Transfer_Test.mp4",
    );
    let dest_s = dest_check.to_string_lossy();
    println!("Rendered NAS dest:\n  {dest_s}");
    if dest_s.contains('{') {
        anyhow::bail!("BUG: destination still contains template tokens: {dest_s}");
    }

    // Tiny verified-like media file via ffmpeg.
    let staging = std::env::temp_dir().join("lemg-transfer-test");
    std::fs::create_dir_all(&staging)?;
    let local = staging.join("LEMG_Records_Transfer_Test.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=640x360:d=1",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            local.to_str().unwrap(),
        ])
        .status()?;
    if !status.success() {
        anyhow::bail!("ffmpeg failed to create test media");
    }
    let local_hash = sha256_file(&local)?;
    let local_len = std::fs::metadata(&local)?.len();
    println!("Local test file: {} ({} bytes, sha256 {})", local.display(), local_len, local_hash);

    let dest = nas::nas_destination(
        &config,
        "LEMG Transfer Test",
        "2026-04-08",
        "Closing Session",
        "ISO",
        "LEMG_Records_Transfer_Test.mp4",
    );
    println!("Copying via nas::copy_to_nas → {}", dest.display());

    let (written_path, bytes, ok) = nas::copy_to_nas(
        &config,
        &local,
        &dest,
        Some(&local_hash),
        Path::new(""), // empty source root → skip source-guard overlap for this smoke test
        |done, total, pct| {
            if done == total || done % (512 * 1024) == 0 {
                eprint!("\r  progress {pct:.1}% ({done}/{total})");
            }
        },
    )?;
    eprintln!();
    println!("Result: path={} bytes={bytes} checksum_ok={ok}", written_path.display());

    let remote_hash = sha256_file(&written_path)?;
    if !remote_hash.eq_ignore_ascii_case(&local_hash) {
        anyhow::bail!("REMOTE HASH MISMATCH local={local_hash} remote={remote_hash}");
    }
    println!("PASS: NAS transfer verified (size + sha256 match)");
    println!("File left at: {}", written_path.display());
    println!("(Safe to delete the LEMG Transfer Test folder on the NAS when done.)");

    // Dropbox: only if key + refresh token present.
    if config.dropbox_app_key.trim().is_empty() {
        println!("SKIP Dropbox: dropbox_app_key is empty in config.json");
    } else if !lemg_records_lib::delivery::dropbox::is_connected() {
        println!("SKIP Dropbox: not connected (no refresh token in Keychain)");
    } else {
        println!("Dropbox connected — uploading same file…");
        let dbx_dest = lemg_records_lib::delivery::dropbox::dropbox_path(
            &config.dropbox_folder_template,
            "LEMG Transfer Test",
            "2026-04-08",
            "Closing Session",
            "ISO",
            "LEMG_Records_Transfer_Test.mp4",
        );
        if dbx_dest.contains('{') {
            anyhow::bail!("BUG: Dropbox dest still has tokens: {dbx_dest}");
        }
        let (n, _, meta) = lemg_records_lib::delivery::dropbox::upload_file(
            &config.dropbox_app_key,
            &local,
            &dbx_dest,
            None,
            |_, _, _, _| {},
        )?;
        println!(
            "PASS Dropbox: bytes={n} remote_size={} hash={:?}",
            meta.size, meta.content_hash
        );
    }

    Ok(())
}

fn dirs_config() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join("Library/Application Support/com.lemg.records/config.json")
}
