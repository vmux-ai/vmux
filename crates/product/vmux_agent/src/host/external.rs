use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_contract::session::history::FileFacts;
use vmux_contract::session::{
    AgentFamily, OperationReceived, ProviderKind, ProviderSessionId, Session, SessionDuplicate,
};
use vmux_ecs::SessionSet;
use vmux_ecs::watch::{
    FileWatch, FileWatchEventKind, FileWatchPlugin, FileWatchSet, WatchCoalesce, WatchMode,
};
use vmux_path::PathIdentity;
use vmux_tool::InventoryChanged;

use self::state::{
    ActivationDirty, ConversationRefreshRequested, ConversationRevision, NativeReaders, Runtime,
    SourceBundle, SourceKind, SourceWatch,
};
pub(crate) use self::text::{
    BoundedLines, PROVIDER_LINE_LIMIT, PROVIDER_READ_LIMIT, PromptText, Timestamp,
};
use self::watch_state::{ProviderConversationChanged, SourceChange, SourceChanges};
use super::acp::environment::{AcpEnvConfig, ProcessAcpEnv};

mod archive;
mod catalog;
mod claude;
pub(crate) mod codex;
mod conversation;
mod history;
mod import;
mod scan;
mod state;
mod text;
mod vibe;
mod watch;
mod watch_state;

pub(super) struct ExternalPlugin;

impl Plugin for ExternalPlugin {
    fn build(&self, app: &mut App) {
        app.world_mut()
            .get_resource_or_insert_with(|| AcpEnvConfig::from(ProcessAcpEnv));
        app.add_plugins((
            FileWatchPlugin,
            catalog::CatalogPlugin,
            import::ImportPlugin,
            archive::ArchivePlugin,
            history::HistoryReadPlugin,
            watch::WatchPlugin,
            scan::ScanPlugin,
        ))
        .add_message::<InventoryChanged>()
        .add_message::<ProviderConversationChanged>()
        .add_message::<OperationReceived>()
        .add_systems(
            Update,
            reconcile_targets
                .after(FileWatchSet::Receive)
                .before(FileWatchSet::Reconcile),
        )
        .configure_sets(
            Update,
            ExternalPhase::ForwardEvents.after(FileWatchSet::Receive),
        )
        .configure_sets(
            Update,
            (
                ExternalPhase::MarkDirty,
                ExternalPhase::Activate,
                ExternalPhase::ArchiveWrite,
                ExternalPhase::CancelScans,
                ExternalPhase::ForwardEvents,
                ExternalPhase::Watch,
                ExternalPhase::ArchiveRefresh,
                ExternalPhase::RequestChanged,
                ExternalPhase::Finish,
                ExternalPhase::Scan,
            )
                .chain()
                .after(SessionSet::CatalogPrepared)
                .before(SessionSet::CatalogReady),
        )
        .configure_sets(
            Update,
            (
                ExternalPhase::Discovery,
                ExternalPhase::RefreshConversations,
            )
                .chain()
                .after(SessionSet::CatalogReady),
        )
        .add_systems(
            Update,
            request_changed_conversations.in_set(ExternalPhase::RequestChanged),
        );
        if app
            .world_mut()
            .query::<&NativeReaders>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("External native readers"),
                NativeReaders::default(),
            ));
        }
        if app
            .world_mut()
            .query::<&ActivationDirty>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("External activation state"),
                ActivationDirty::default(),
            ));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ExternalPhase {
    MarkDirty,
    Activate,
    ArchiveWrite,
    CancelScans,
    ForwardEvents,
    Watch,
    ArchiveRefresh,
    RequestChanged,
    Finish,
    Scan,
    Discovery,
    RefreshConversations,
}

#[derive(Clone)]
struct ConversationSource {
    kind: String,
    sid: String,
    created_at: i64,
}

impl TryFrom<(&ProviderKind, &ProviderSessionId, i64)> for ConversationSource {
    type Error = ();

    fn try_from(
        (kind, sid, created_at): (&ProviderKind, &ProviderSessionId, i64),
    ) -> Result<Self, Self::Error> {
        let agent = kind.0.strip_prefix("acp:").ok_or(())?;
        let family = AgentFamily::from(agent);
        let source = SourceKind::try_from(&family).map_err(|_| ())?;
        if !bool::from(conversation::SessionFileId(&sid.0)) {
            return Err(());
        }
        Ok(Self {
            kind: format!("acp:{}", <&str>::from(source)),
            sid: sid.0.clone(),
            created_at,
        })
    }
}

#[cfg(test)]
impl ConversationSource {
    fn read(
        self,
        paths: &SourcePaths,
        cursor: Option<u64>,
        native: NativeReaders,
        hint: Option<PathBuf>,
        known: Option<FileFacts>,
    ) -> Result<conversation::ReadResult, String> {
        conversation::ReadResult::try_from(history::ConversationReadJob {
            source: self,
            paths: paths.clone(),
            vibe_session_root: None,
            cursor,
            native,
            hint,
            known,
        })
    }
}

#[derive(Component, Clone)]
struct SourcePaths {
    codex: PathBuf,
    claude: PathBuf,
    vibe: PathBuf,
}

impl TryFrom<&AcpEnvConfig> for SourcePaths {
    type Error = ();

    fn try_from(env: &AcpEnvConfig) -> Result<Self, Self::Error> {
        if env.demo_isolated {
            let codex = env.codex_home.clone().ok_or(())?;
            let claude = env.claude_config_dir.clone().ok_or(())?;
            let vibe = env.vibe_home.clone().ok_or(())?;
            return Ok(Self {
                codex,
                claude,
                vibe,
            });
        }
        let home = vmux_path::UserHome::try_from(())
            .ok()
            .map(PathBuf::from)
            .ok_or(())?;
        Ok(Self {
            codex: env
                .codex_home
                .clone()
                .unwrap_or_else(|| home.join(".codex")),
            claude: env
                .claude_config_dir
                .clone()
                .unwrap_or_else(|| home.join(".claude")),
            vibe: env.vibe_home.clone().unwrap_or_else(|| home.join(".vibe")),
        })
    }
}

impl TryFrom<(&SourcePaths, FileWatchEventKind, &Path)> for SourceChange {
    type Error = ();

    fn try_from(
        (paths, kind, path): (&SourcePaths, FileWatchEventKind, &Path),
    ) -> Result<Self, Self::Error> {
        let [resolved, codex, claude, vibe_root] = [path, &paths.codex, &paths.claude, &paths.vibe]
            .map(|raw| {
                let mut existing = raw.to_path_buf();
                let mut suffix = Vec::new();
                while !existing.exists() {
                    let Some(name) = existing.file_name() else {
                        return PathBuf::from(PathIdentity::from(raw));
                    };
                    suffix.push(name.to_os_string());
                    if !existing.pop() {
                        return PathBuf::from(PathIdentity::from(raw));
                    }
                }
                let mut base = PathBuf::from(PathIdentity::from(&existing));
                for part in suffix.into_iter().rev() {
                    base.push(part);
                }
                base
            });
        let codex_index = codex.join("session_index.jsonl");
        let codex_sessions = codex.join("sessions");
        let claude_history = claude.join("history.jsonl");
        let vibe = vibe_root.join("logs/session");
        if resolved == codex || resolved == codex_index || resolved == codex_sessions {
            return Ok(SourceChange::Scan(SourceKind::Codex));
        }
        if resolved.starts_with(&codex_sessions) {
            if matches!(
                kind,
                FileWatchEventKind::Modified | FileWatchEventKind::Renamed
            ) && path.extension().and_then(|extension| extension.to_str()) == Some("jsonl")
            {
                return Ok(SourceChange::CodexActivity(path.to_path_buf()));
            }
            if matches!(
                kind,
                FileWatchEventKind::Created | FileWatchEventKind::Removed
            ) {
                return Ok(SourceChange::Scan(SourceKind::Codex));
            }
            return Err(());
        }
        if resolved.parent() == Some(codex.as_path())
            && resolved
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("state_")
                        && (name.ends_with(".sqlite") || name.ends_with(".sqlite-wal"))
                })
        {
            return Ok(SourceChange::CodexArchives);
        }
        if resolved == claude || resolved == claude_history {
            return Ok(SourceChange::Scan(SourceKind::Claude));
        }
        if resolved == vibe || resolved.starts_with(&vibe) || vibe.starts_with(&resolved) {
            return Ok(SourceChange::Scan(SourceKind::Vibe));
        }
        Err(())
    }
}

fn reconcile_targets(
    mut runtime: Query<(&mut Runtime, &SourcePaths)>,
    existing: Query<(Entity, &FileWatch), With<SourceWatch>>,
    mut commands: Commands,
) {
    let Ok((mut runtime, paths)) = runtime.single_mut() else {
        for (entity, _) in &existing {
            commands.entity(entity).despawn();
        }
        return;
    };
    if !runtime.watches_dirty {
        return;
    }
    runtime.watches_dirty = false;
    let mut targets = Vec::new();
    if runtime.manager && runtime.sources.contains(&SourceKind::Codex) {
        targets.push((paths.codex.clone(), false));
    }
    if runtime.sources.contains(&SourceKind::Codex) || runtime.watch_codex_activity {
        targets.push((paths.codex.join("sessions"), true));
    }
    if runtime.sources.contains(&SourceKind::Claude) {
        targets.push((paths.claude.clone(), false));
    }
    if runtime.sources.contains(&SourceKind::Vibe) {
        targets.push((paths.vibe.join("logs/session"), true));
    }
    let mut desired = HashMap::new();
    for (target, recursive) in targets {
        let mut path = target.clone();
        while !path.exists() && path.pop() {}
        if !path.exists() {
            continue;
        }
        let recursive = recursive && path == target;
        desired
            .entry(path)
            .and_modify(|current| *current |= recursive)
            .or_insert(recursive);
    }
    runtime.watched = desired.clone();
    let mut kept = HashSet::new();
    for (entity, current) in &existing {
        let path = current.path.clone();
        let expected = desired.get(&path).copied().map(|recursive| {
            if recursive {
                WatchMode::Recursive
            } else {
                WatchMode::NonRecursive
            }
        });
        match expected {
            Some(mode) if current.mode == mode && kept.insert(path) => {}
            _ => {
                commands.entity(entity).despawn();
            }
        }
    }
    let codex_sessions = paths.codex.join("sessions");
    for (path, recursive) in desired {
        if kept.contains(&path) {
            continue;
        }
        let window = if path == codex_sessions {
            SourceChanges::ACTIVITY_REFRESH_INTERVAL
        } else {
            SourceChanges::SCAN_DEBOUNCE
        };
        let file_watch = if recursive {
            FileWatch::recursive(path)
        } else {
            FileWatch::non_recursive(path)
        };
        commands.spawn((
            Name::new("ACP source watch"),
            SourceWatch,
            file_watch,
            WatchCoalesce::new(window).with_max_latency(SourceChanges::SCAN_MAX_LATENCY),
        ));
    }
}

fn request_changed_conversations(
    mut changed: PopulatedMessageReader<ProviderConversationChanged>,
    mut sessions: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            &mut vmux_ecs::LastActivatedAt,
            Option<&ConversationRevision>,
            Option<&mut ConversationRefreshRequested>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    mut commands: Commands,
) {
    for changed in changed.read() {
        for (session, kind, sid, mut activated_at, revision, requested) in &mut sessions {
            let matches = (changed.session.kind.0 == kind.0 && changed.session.id.0 == sid.0)
                || (changed.session.id.0 == sid.0
                    && AgentFamily::from(
                        changed
                            .session
                            .kind
                            .0
                            .strip_prefix("acp:")
                            .unwrap_or_default(),
                    ) == AgentFamily::from(kind.0.strip_prefix("acp:").unwrap_or_default())
                    && ConversationSource::try_from((kind, sid, 0)).is_ok());
            if !matches {
                continue;
            }
            activated_at.0 = activated_at.0.max(changed.updated_at);
            if revision.is_some_and(|revision| revision.0 >= changed.updated_at) {
                continue;
            }
            if let Some(mut requested) = requested {
                requested.0 = requested.0.max(changed.updated_at);
            } else {
                commands
                    .entity(session)
                    .insert(ConversationRefreshRequested(changed.updated_at));
            }
        }
    }
}

#[cfg(test)]
mod tests;
