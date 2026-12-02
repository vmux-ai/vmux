use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::Instant;

use bevy_ecs::prelude::*;

use super::info::RepoInfoCache;
use super::targets::GitWatchTarget;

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

    pub(super) fn wake(&self) {
        let waker = self.0.lock().ok().and_then(|slot| slot.clone());
        if let Some(waker) = waker {
            waker.wake_by_ref();
        }
    }

    pub(super) fn current(&self) -> Option<std::task::Waker> {
        self.0.lock().ok().and_then(|slot| slot.clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum GitWatchDeadlineOwner {
    Subscriptions,
    RepoInfo,
}

#[derive(Resource, Clone, Default)]
pub(super) struct GitWatchDeadline {
    state: Arc<(Mutex<GitWatchDeadlineState>, Condvar)>,
}

#[derive(Default)]
struct GitWatchDeadlineState {
    deadlines: HashMap<GitWatchDeadlineOwner, Instant>,
    proxy: Option<std::task::Waker>,
    shared: Option<SharedWake>,
    worker_started: bool,
}

impl GitWatchDeadline {
    pub(super) fn schedule(
        &self,
        owner: GitWatchDeadlineOwner,
        deadline: Instant,
        proxy: Option<&vmux_ecs::JobWake>,
    ) {
        if let Some(proxy) = proxy {
            self.schedule_inner(owner, deadline, Some(&proxy.0), None);
        }
    }

    pub(super) fn schedule_shared(
        &self,
        owner: GitWatchDeadlineOwner,
        deadline: Instant,
        wake: &SharedWake,
    ) {
        self.schedule_inner(owner, deadline, None, Some(wake));
    }

    fn schedule_inner(
        &self,
        owner: GitWatchDeadlineOwner,
        deadline: Instant,
        proxy: Option<&std::task::Waker>,
        shared: Option<&SharedWake>,
    ) {
        let start_worker = {
            let (state, wake) = &*self.state;
            let Ok(mut state) = state.lock() else {
                return;
            };
            if state
                .deadlines
                .get(&owner)
                .is_some_and(|current| *current <= deadline)
            {
                return;
            }
            state.deadlines.insert(owner, deadline);
            if let Some(shared) = shared {
                state.shared = Some(shared.clone());
                if let Some(current) = shared.current() {
                    state.proxy = Some(current);
                }
            } else if let Some(proxy) = proxy {
                state.proxy = Some(proxy.clone());
            }
            let start_worker = !state.worker_started;
            state.worker_started = true;
            wake.notify_one();
            start_worker
        };
        if start_worker {
            let state = Arc::clone(&self.state);
            let _ = std::thread::Builder::new()
                .name("vmux-git-watch-deadline".to_string())
                .spawn(move || GitWatchDeadlineState::run(state));
        }
    }

    pub(super) fn cancel(&self, owner: GitWatchDeadlineOwner) {
        let (state, wake) = &*self.state;
        let Ok(mut state) = state.lock() else {
            return;
        };
        if state.deadlines.remove(&owner).is_some() {
            wake.notify_one();
        }
    }
}

impl GitWatchDeadlineState {
    fn run(state: Arc<(Mutex<Self>, Condvar)>) {
        let (lock, wake) = &*state;
        let Ok(mut current) = lock.lock() else {
            return;
        };
        loop {
            let Some(deadline) = current.deadlines.values().copied().min() else {
                let Ok(next) = wake.wait(current) else {
                    return;
                };
                current = next;
                continue;
            };
            let delay = deadline.saturating_duration_since(Instant::now());
            if !delay.is_zero() {
                let Ok((next, timeout)) = wake.wait_timeout(current, delay) else {
                    return;
                };
                current = next;
                if !timeout.timed_out()
                    || current.deadlines.values().copied().min() != Some(deadline)
                {
                    continue;
                }
            }
            let now = Instant::now();
            current.deadlines.retain(|_, deadline| *deadline > now);
            let shared = current.shared.clone();
            let proxy = current.proxy.clone();
            drop(current);
            if let Some(waker) = shared.and_then(|shared| shared.current()).or(proxy) {
                waker.wake_by_ref();
            }
            let Ok(next) = lock.lock() else {
                return;
            };
            current = next;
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
