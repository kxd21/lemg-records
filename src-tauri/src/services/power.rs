//! Keep the Mac awake while pipeline work is running.
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

static CAFFEINATE: Mutex<Option<Child>> = Mutex::new(None);

/// Hold an assertion (via `caffeinate`) while jobs are active.
pub fn ensure_awake() {
    let mut slot = CAFFEINATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(child) = slot.as_mut() {
        if child.try_wait().ok().flatten().is_none() {
            return; // still running
        }
    }
    match Command::new("caffeinate")
        .args(["-dims"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => {
            log::info!("sleep prevention: caffeinate started (pid {})", child.id());
            *slot = Some(child);
        }
        Err(e) => log::warn!("sleep prevention unavailable: {e}"),
    }
}

pub fn allow_sleep() {
    let mut slot = CAFFEINATE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut child) = slot.take() {
        let _ = child.kill();
        let _ = child.wait();
        log::info!("sleep prevention: caffeinate stopped");
    }
}
