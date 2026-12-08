use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use vmux_session::{AgentFamily, ProviderKind, ProviderSessionId, ProviderSessionKey};

use super::{ConversationSource, SourceKind, codex};

pub(super) struct SourceWatchEvents {
    pub(super) sender: mpsc::Sender<SourceChange>,
    pub(super) receiver: mpsc::Receiver<SourceChanges>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ConversationTarget {
    pub(super) session: ProviderSessionKey,
    pub(super) path: PathBuf,
}

impl ConversationTarget {
    pub(super) fn change(&self) -> SourceChange {
        let updated_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64;
        SourceChange::ConversationActivity(self.session.clone(), updated_at)
    }
}

pub(super) struct ConversationWatch {
    pub(super) sender: mpsc::Sender<HashSet<ConversationTarget>>,
    pub(super) paths: HashSet<ConversationTarget>,
}

impl ConversationWatch {
    pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(250);

    pub(super) fn start(changes: mpsc::Sender<SourceChange>) -> Self {
        let (sender, receiver) = mpsc::channel::<HashSet<ConversationTarget>>();
        let worker = std::thread::Builder::new()
            .name("vmux-acp-conversation-watch".to_string())
            .spawn(move || {
                let mut files = HashMap::<ConversationTarget, Option<ConversationStamp>>::new();
                loop {
                    let paths = if files.is_empty() {
                        match receiver.recv() {
                            Ok(paths) => paths,
                            Err(_) => break,
                        }
                    } else {
                        match receiver.recv_timeout(Self::POLL_INTERVAL) {
                            Ok(paths) => paths,
                            Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                for (path, previous) in &mut files {
                                    let current = ConversationStamp::read(&path.path);
                                    if *previous != current {
                                        *previous = current;
                                        let _ = changes.send(path.change());
                                    }
                                }
                                continue;
                            }
                        }
                    };
                    files.retain(|path, _| paths.contains(path));
                    for path in paths {
                        if files.contains_key(&path) {
                            continue;
                        }
                        let stamp = ConversationStamp::read(&path.path);
                        files.insert(path.clone(), stamp);
                        let _ = changes.send(path.change());
                    }
                }
            });
        if let Err(error) = worker {
            bevy::log::warn!("ACP conversation watch init failed: {error}");
        }
        Self {
            sender,
            paths: HashSet::new(),
        }
    }

    pub(super) fn set_paths(&mut self, paths: HashSet<ConversationTarget>) {
        if self.paths == paths {
            return;
        }
        let _ = self.sender.send(paths.clone());
        self.paths = paths;
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct ConversationStamp {
    pub(super) length: u64,
    pub(super) modified: std::time::SystemTime,
}

impl ConversationStamp {
    pub(super) fn read(path: &Path) -> Option<Self> {
        let metadata = crate::driver::fs::ExternalFsIo::symlink_metadata(path).ok()?;
        if !metadata.file_type().is_file() {
            return None;
        }
        Some(Self {
            length: metadata.len(),
            modified: metadata.modified().ok()?,
        })
    }
}

impl SourceWatchEvents {
    pub(super) fn start(wake: Option<Waker>) -> Self {
        let (input_tx, input_rx) = mpsc::channel::<SourceChange>();
        let (output_tx, output_rx) = mpsc::channel::<SourceChanges>();
        let worker = std::thread::Builder::new()
            .name("vmux-acp-session-watch-debounce".to_string())
            .spawn(move || {
                while let Ok(change) = input_rx.recv() {
                    let started = Instant::now();
                    let mut changes = SourceChanges::default();
                    changes.insert(change);
                    let mut disconnected = false;
                    while let Some(remaining) = changes.max_latency().checked_sub(started.elapsed())
                    {
                        let timeout = changes.debounce().min(remaining);
                        match input_rx.recv_timeout(timeout) {
                            Ok(change) => changes.insert(change),
                            Err(mpsc::RecvTimeoutError::Timeout) => break,
                            Err(mpsc::RecvTimeoutError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                    }
                    if output_tx.send(changes).is_err() {
                        break;
                    }
                    if let Some(wake) = wake.as_ref() {
                        wake.wake_by_ref();
                    }
                    if disconnected {
                        break;
                    }
                }
            });
        if let Err(error) = worker {
            bevy::log::warn!("ACP provider watch debounce init failed: {error}");
        }
        Self {
            sender: input_tx,
            receiver: output_rx,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SourceChange {
    Scan(SourceKind),
    CodexActivity(PathBuf),
    ConversationActivity(ProviderSessionKey, i64),
    CodexArchives,
}

#[derive(Message)]
pub(super) struct ProviderConversationChanged {
    pub(super) session: ProviderSessionKey,
    pub(super) updated_at: i64,
}

impl ProviderConversationChanged {
    pub(super) fn codex(activity: &codex::RolloutActivity) -> Self {
        Self {
            session: ProviderSessionKey::new(
                ProviderKind("acp:codex".to_string()),
                ProviderSessionId(activity.sid().to_string()),
            ),
            updated_at: activity.updated_at().0,
        }
    }
}

pub(super) struct ProviderConversationChangedOps<'a>(pub(super) &'a ProviderConversationChanged);

impl ProviderConversationChangedOps<'_> {
    pub(super) fn matches(&self, kind: &str, sid: &str) -> bool {
        if self.0.session.matches(kind, sid) {
            return true;
        }
        self.0.session.id.0 == sid
            && AgentFamily::of(
                self.0
                    .session
                    .kind
                    .0
                    .strip_prefix("acp:")
                    .unwrap_or_default(),
            ) == AgentFamily::of(kind.strip_prefix("acp:").unwrap_or_default())
            && ConversationSource::new(
                &ProviderKind(kind.into()),
                &ProviderSessionId(sid.into()),
                0,
            )
            .is_some()
    }
}

#[derive(Default)]
pub(super) struct SourceChanges {
    pub(super) conversations: HashMap<ProviderSessionKey, i64>,
    pub(super) scans: HashSet<SourceKind>,
    pub(super) codex_activity: HashSet<PathBuf>,
    pub(super) codex_archives: bool,
}

impl SourceChanges {
    const SCAN_DEBOUNCE: Duration = Duration::from_millis(350);
    const SCAN_MAX_LATENCY: Duration = Duration::from_secs(2);
    const ACTIVITY_REFRESH_INTERVAL: Duration = Duration::from_millis(100);

    pub(super) fn insert(&mut self, change: SourceChange) {
        match change {
            SourceChange::Scan(source) => {
                self.scans.insert(source);
            }
            SourceChange::CodexActivity(path) => {
                self.codex_activity.insert(path);
            }
            SourceChange::ConversationActivity(session, revision) => {
                self.conversations
                    .entry(session)
                    .and_modify(|current| *current = (*current).max(revision))
                    .or_insert(revision);
            }
            SourceChange::CodexArchives => self.codex_archives = true,
        }
    }

    pub(super) fn extend(&mut self, changes: Self) {
        for (session, revision) in changes.conversations {
            self.insert(SourceChange::ConversationActivity(session, revision));
        }
        self.scans.extend(changes.scans);
        self.codex_activity.extend(changes.codex_activity);
        self.codex_archives |= changes.codex_archives;
    }

    pub(super) fn is_empty(&self) -> bool {
        self.scans.is_empty()
            && self.codex_activity.is_empty()
            && self.conversations.is_empty()
            && !self.codex_archives
    }

    pub(super) fn debounce(&self) -> Duration {
        if self.scans.is_empty()
            && !self.codex_archives
            && (!self.codex_activity.is_empty() || !self.conversations.is_empty())
        {
            Self::ACTIVITY_REFRESH_INTERVAL
        } else {
            Self::SCAN_DEBOUNCE
        }
    }

    pub(super) fn max_latency(&self) -> Duration {
        if self.scans.is_empty()
            && !self.codex_archives
            && (!self.codex_activity.is_empty() || !self.conversations.is_empty())
        {
            Self::ACTIVITY_REFRESH_INTERVAL
        } else {
            Self::SCAN_MAX_LATENCY
        }
    }
}
