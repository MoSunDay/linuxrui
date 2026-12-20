//! Coalescing off-thread config persistence & desktop font-sync worker for
//! `m0-settings`.
//!
//! Keeps double-`fsync` `config.toml` writes and desktop toolkit fan-out
//! (`gsettings`, `xrdb`, `xsettingsd`, `fcitx5-remote`) completely off the
//! Wayland UI loop so slider drags stay butter-smooth at 60–120 FPS, while
//! guaranteeing the final pending save flushes cleanly before process exit.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use config_core::Config;

use crate::apply;
use crate::model::Edits;

/// Short coalesce window collapsing rapid slider-drag saves into one atomic write.
const DRAG_COALESCE: Duration = Duration::from_millis(60);

pub struct SaveWorker {
    tx: Option<Sender<Edits>>,
    join: Option<JoinHandle<()>>,
}

impl SaveWorker {
    pub fn spawn(save_path: Option<PathBuf>, base: Config) -> Self {
        let (tx, rx) = mpsc::channel::<Edits>();
        let join = thread::spawn(move || run_worker(rx, save_path, base));
        Self {
            tx: Some(tx),
            join: Some(join),
        }
    }

    pub fn enqueue(&self, edits: Edits) {
        if let Some(tx) = self.tx.as_ref() {
            let _ = tx.send(edits);
        }
    }
}

impl Drop for SaveWorker {
    fn drop(&mut self) {
        // Close sender so the worker flushes any pending latest edit and exits cleanly.
        self.tx.take();
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn run_worker(rx: Receiver<Edits>, save_path: Option<PathBuf>, base: Config) {
    while let Ok(mut latest) = rx.recv() {
        // Coalesce bursty slider drag updates into the most recent `Edits`.
        while let Ok(newer) = rx.recv_timeout(DRAG_COALESCE) {
            latest = newer;
        }
        persist_once(&save_path, &base, &latest);
    }
}

fn persist_once(save_path: &Option<PathBuf>, base: &Config, edits: &Edits) {
    match save_path {
        Some(path) => {
            let disk = path.is_file().then(|| config_core::io::load(path));
            match apply::resolve_save_base(base, disk) {
                Ok(latest_base) => {
                    let cfg = apply::edits_to_config(&latest_base, edits);
                    let _ = apply::save_config(path, &cfg);
                }
                Err(e) => {
                    eprintln!("m0-settings: {}", apply::save_token(path, &Err(e)));
                }
            }
        }
        None => eprintln!("m0-settings: SETTINGS_SAVE_ERR kind=no-path"),
    }
}
