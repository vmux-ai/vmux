use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bevy_ecs::prelude::*;
use vmux_contract::session::{ProviderKind, ProviderSessionId, ProviderSessionKey};
use vmux_ecs::channel::ChannelSender;

use super::{SourceKind, codex};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ConversationTarget {
    pub(super) session: ProviderSessionKey,
    pub(super) path: PathBuf,
}

impl From<&ConversationTarget> for SourceChange {
    fn from(target: &ConversationTarget) -> Self {
        let updated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(i64::MAX as u128) as i64;
        SourceChange::ConversationActivity(target.session.clone(), updated_at)
    }
}

pub(super) struct ConversationWatch {
    pub(super) sender: mpsc::Sender<HashSet<ConversationTarget>>,
    pub(super) paths: HashSet<ConversationTarget>,
}

impl ConversationWatch {
    pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(250);

    pub(super) fn start(changes: ChannelSender<SourceChange>) -> Self {
        let (sender, receiver) = mpsc::channel::<HashSet<ConversationTarget>>();
        let worker = thread::Builder::new()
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
                                    let current =
                                        ConversationStamp::try_from(path.path.as_path()).ok();
                                    if *previous != current {
                                        *previous = current;
                                        let _ = changes.send(SourceChange::from(path));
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
                        let stamp = ConversationStamp::try_from(path.path.as_path()).ok();
                        let change = SourceChange::from(&path);
                        files.insert(path, stamp);
                        let _ = changes.send(change);
                    }
                }
            });
        if let Err(error) = worker {
            tracing::warn!("ACP conversation watch init failed: {error}");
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
    pub(super) modified: SystemTime,
}

impl TryFrom<&Path> for ConversationStamp {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let metadata = path.symlink_metadata().map_err(|_| ())?;
        if !metadata.file_type().is_file() {
            return Err(());
        }
        Ok(Self {
            length: metadata.len(),
            modified: metadata.modified().map_err(|_| ())?,
        })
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

#[derive(Default)]
pub(super) struct SourceChanges {
    pub(super) conversations: HashMap<ProviderSessionKey, i64>,
    pub(super) scans: HashSet<SourceKind>,
    pub(super) codex_activity: HashSet<PathBuf>,
    pub(super) codex_archives: bool,
}

impl SourceChanges {
    pub(super) const SCAN_DEBOUNCE: Duration = Duration::from_millis(350);
    pub(super) const SCAN_MAX_LATENCY: Duration = Duration::from_secs(2);
    pub(super) const ACTIVITY_REFRESH_INTERVAL: Duration = Duration::from_millis(100);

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

    pub(super) fn is_empty(&self) -> bool {
        self.scans.is_empty()
            && self.codex_activity.is_empty()
            && self.conversations.is_empty()
            && !self.codex_archives
    }
}
