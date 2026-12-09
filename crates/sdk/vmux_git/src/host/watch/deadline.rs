use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use bevy_ecs::prelude::*;

use super::info::RepoInfoCache;
use super::targets::GitWatchTarget;

#[derive(Component)]
pub(super) struct SubscriptionDeadline;

pub(super) struct SubscriptionRetryDeadline;

pub(super) struct RepoInfoMaintenanceDeadline;

#[derive(Clone, Default)]
pub(super) struct SharedWake(Arc<Mutex<Option<std::task::Waker>>>);

impl SharedWake {
    pub(super) fn new(waker: Option<std::task::Waker>) -> Self {
        Self(Arc::new(Mutex::new(waker)))
    }

    pub(super) fn set(&self, waker: std::task::Waker) {
        if let Ok(mut slot) = self.0.lock() {
            *slot = Some(waker);
        }
    }

    pub(super) fn is_set(&self) -> bool {
        self.0.lock().ok().is_some_and(|slot| slot.is_some())
    }

    pub(super) fn wake(&self) {
        let waker = self.0.lock().ok().and_then(|slot| slot.clone());
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }
}

#[derive(Default)]
pub(super) struct GitWatchBatch {
    pub(super) paths: HashSet<PathBuf>,
    pub(super) overflow: bool,
}

impl GitWatchBatch {
    pub(super) fn extend(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        for path in paths {
            if self.overflow || GitWatchTarget::is_lock_path(&path) {
                continue;
            }
            if !self.paths.contains(&path) && self.paths.len() >= RepoInfoCache::WATCH_EVENT_LIMIT {
                self.paths.clear();
                self.overflow = true;
                continue;
            }
            self.paths.insert(path);
        }
    }

    fn is_empty(&self) -> bool {
        !self.overflow && self.paths.is_empty()
    }

    fn mark_overflow(&mut self) {
        self.paths.clear();
        self.overflow = true;
    }
}

#[derive(Clone)]
pub(super) struct GitWatchSender {
    pub(super) sender: mpsc::SyncSender<Vec<PathBuf>>,
    pub(super) overflow: Arc<AtomicBool>,
}

impl GitWatchSender {
    pub(super) fn send(&self, mut paths: Vec<PathBuf>) {
        if paths.len() > RepoInfoCache::WATCH_EVENT_LIMIT {
            paths.clear();
            self.overflow.store(true, Ordering::Release);
        }
        match self.sender.try_send(paths) {
            Ok(()) | Err(mpsc::TrySendError::Disconnected(_)) => {}
            Err(mpsc::TrySendError::Full(_)) => {
                self.overflow.store(true, Ordering::Release);
                let _ = self.sender.try_send(Vec::new());
            }
        }
    }
}

pub(super) struct GitWatchEvents {
    pub(super) sender: GitWatchSender,
    pub(super) receiver: mpsc::Receiver<GitWatchBatch>,
}

impl GitWatchEvents {
    pub(super) fn start(wake: SharedWake) -> Self {
        let (input_tx, input_rx) =
            mpsc::sync_channel::<Vec<PathBuf>>(RepoInfoCache::WATCH_INPUT_CAPACITY);
        let (output_tx, output_rx) =
            mpsc::sync_channel::<GitWatchBatch>(RepoInfoCache::WATCH_OUTPUT_CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        let worker_overflow = Arc::clone(&overflow);
        let worker = std::thread::Builder::new()
            .name("vmux-git-watch-debounce".to_string())
            .spawn(move || {
                while let Ok(paths) = input_rx.recv() {
                    let started = Instant::now();
                    let mut batch = GitWatchBatch::default();
                    batch.extend(paths);
                    if worker_overflow.swap(false, Ordering::AcqRel) {
                        batch.mark_overflow();
                    }
                    let mut disconnected = false;
                    while let Some(remaining) =
                        RepoInfoCache::WATCH_MAX_LATENCY.checked_sub(started.elapsed())
                    {
                        let timeout = RepoInfoCache::WATCH_DEBOUNCE.min(remaining);
                        match input_rx.recv_timeout(timeout) {
                            Ok(paths) => batch.extend(paths),
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                        if worker_overflow.swap(false, Ordering::AcqRel) {
                            batch.mark_overflow();
                        }
                    }
                    if worker_overflow.swap(false, Ordering::AcqRel) {
                        batch.mark_overflow();
                    }
                    if !batch.is_empty() {
                        if output_tx.send(batch).is_err() {
                            break;
                        }
                        wake.wake();
                    }
                    if disconnected {
                        break;
                    }
                }
            });
        if let Err(error) = worker {
            tracing::warn!("git watch debounce init failed: {error}");
        }
        Self {
            sender: GitWatchSender {
                sender: input_tx,
                overflow,
            },
            receiver: output_rx,
        }
    }
}
