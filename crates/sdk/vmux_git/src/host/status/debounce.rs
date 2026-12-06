use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::sync::mpsc;
use std::time::Instant;

use bevy_ecs::prelude::*;

use super::scheduler::GitStatusRefresh;

#[derive(Resource)]
pub(super) struct GitStatusScheduler {
    sender: mpsc::Sender<ScheduledGitStatusWake>,
}

struct ScheduledGitStatusWake {
    target: Entity,
    revision: u64,
    due: Instant,
    wake: Option<std::task::Waker>,
}

impl PartialEq for ScheduledGitStatusWake {
    fn eq(&self, other: &Self) -> bool {
        self.due == other.due && self.target == other.target && self.revision == other.revision
    }
}

impl Eq for ScheduledGitStatusWake {}

impl PartialOrd for ScheduledGitStatusWake {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScheduledGitStatusWake {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.due
            .cmp(&other.due)
            .then(self.target.cmp(&other.target))
            .then(self.revision.cmp(&other.revision))
    }
}

impl Default for GitStatusScheduler {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("vmux-git-status-debounce".to_string())
            .spawn(move || StatusSchedulerHandle::run(receiver));
        Self { sender }
    }
}

pub(super) struct StatusSchedulerHandle<'a>(pub(super) &'a GitStatusScheduler);

impl StatusSchedulerHandle<'_> {
    pub(super) fn schedule(&self, target: Entity, refresh: &GitStatusRefresh) {
        let _ = self.0.sender.send(ScheduledGitStatusWake {
            target,
            revision: refresh.revision,
            due: refresh.due,
            wake: refresh.wake.clone(),
        });
    }

    fn run(receiver: mpsc::Receiver<ScheduledGitStatusWake>) {
        let mut pending = BinaryHeap::<Reverse<ScheduledGitStatusWake>>::new();
        let mut latest = HashMap::<Entity, u64>::new();
        loop {
            let received = match pending.peek() {
                Some(Reverse(next)) => {
                    let timeout = next.due.saturating_duration_since(Instant::now());
                    receiver.recv_timeout(timeout)
                }
                None => match receiver.recv() {
                    Ok(value) => {
                        latest.insert(value.target, value.revision);
                        pending.push(Reverse(value));
                        continue;
                    }
                    Err(_) => return,
                },
            };
            match received {
                Ok(value) => {
                    latest.insert(value.target, value.revision);
                    pending.push(Reverse(value));
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    let mut wake = None;
                    while pending.peek().is_some_and(|next| next.0.due <= now) {
                        let Some(Reverse(next)) = pending.pop() else {
                            break;
                        };
                        if latest.get(&next.target) != Some(&next.revision) {
                            continue;
                        }
                        latest.remove(&next.target);
                        wake = wake.or(next.wake);
                    }
                    if let Some(wake) = wake {
                        wake.wake_by_ref();
                    }
                }
            }
        }
    }
}
