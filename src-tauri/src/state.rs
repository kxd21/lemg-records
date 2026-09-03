use crate::config::AppConfig;
use parking_lot::{Mutex, RwLock};
use rusqlite::Connection;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

pub struct JobControl {
    pub paused: AtomicBool,
    pub cancel_recordings: Mutex<HashSet<i64>>,
    pub kill_ffmpeg_pid: Mutex<Option<u32>>,
}

impl JobControl {
    pub fn new() -> Self {
        Self {
            paused: AtomicBool::new(false),
            cancel_recordings: Mutex::new(HashSet::new()),
            kill_ffmpeg_pid: Mutex::new(None),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    pub fn request_cancel(&self, recording_id: i64) {
        self.cancel_recordings.lock().insert(recording_id);
    }

    pub fn take_cancel(&self, recording_id: i64) -> bool {
        self.cancel_recordings.lock().remove(&recording_id)
    }

    pub fn is_cancelled(&self, recording_id: i64) -> bool {
        self.cancel_recordings.lock().contains(&recording_id)
    }
}

pub struct AppState {
    pub db: Mutex<Connection>,
    pub config: RwLock<AppConfig>,
    pub paths: crate::paths::AppPaths,
    pub control: Arc<JobControl>,
    pub wake_tx: Mutex<Sender<()>>,
}

impl AppState {
    pub fn new(
        db: Connection,
        config: AppConfig,
        paths: crate::paths::AppPaths,
    ) -> (Arc<Self>, Receiver<()>) {
        let (wake_tx, wake_rx) = mpsc::channel();
        let state = Arc::new(Self {
            db: Mutex::new(db),
            config: RwLock::new(config),
            paths,
            control: Arc::new(JobControl::new()),
            wake_tx: Mutex::new(wake_tx),
        });
        (state, wake_rx)
    }

    pub fn wake(&self) {
        let tx = self.wake_tx.lock();
        let _ = tx.send(());
    }
}
