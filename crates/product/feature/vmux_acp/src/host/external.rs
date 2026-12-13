use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::watch::{
    FileWatch, FileWatchEvent, FileWatchEventKind, FileWatchPlugin, FileWatchSet, WatchMode,
};
use vmux_path::PathIdentity;
use vmux_session::history::FileFacts;
use vmux_session::provider::{Prepared as CatalogPrepared, Ready as CatalogReady};
use vmux_session::{AgentFamily, ProviderKind, ProviderSessionId, Session, SessionDuplicate};
use vmux_tool::ToolInventoryChanged;

use self::state::{
    ActivationDirty, ConversationRefreshRequested, ConversationRevision, NativeReaders, Runtime,
    SourceKind, SourceWatch,
};
pub(crate) use self::text::{
    BoundedLines, PROVIDER_LINE_LIMIT, PROVIDER_READ_LIMIT, PromptText, Reader, Timestamp,
};
use self::watch_state::{ProviderConversationChanged, SourceChange};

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

impl bevy_app::prelude::Plugin for ExternalPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_session::provider::ProviderPlugin>() {
            app.add_plugins(vmux_session::provider::ProviderPlugin);
        }
        app.add_plugins((
            FileWatchPlugin,
            catalog::CatalogPlugin,
            import::ImportPlugin,
            archive::ArchivePlugin,
            history::HistoryReadPlugin,
            watch::WatchPlugin,
            scan::ScanPlugin,
        ))
        .init_resource::<NativeReaders>()
        .init_resource::<ActivationDirty>()
        .add_message::<ToolInventoryChanged>()
        .add_message::<ProviderConversationChanged>()
        .add_message::<vmux_session::OperationReceived>()
        .add_systems(
            Update,
            reconcile_targets
                .after(FileWatchSet::Receive)
                .before(FileWatchSet::Reconcile),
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
                .after(CatalogPrepared)
                .before(CatalogReady),
        )
        .configure_sets(
            Update,
            (
                ExternalPhase::Discovery,
                ExternalPhase::RefreshConversations,
            )
                .chain()
                .after(CatalogReady),
        )
        .add_systems(
            Update,
            request_changed_conversations.in_set(ExternalPhase::RequestChanged),
        );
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

struct ConversationSource {
    kind: String,
    sid: String,
    created_at: i64,
}

impl ConversationSource {
    fn before(
        &self,
        path: &Path,
        boundary: vmux_session::history::Boundary,
        known: &FileFacts,
    ) -> Result<conversation::ReadResult, String> {
        let family = AgentFamily::of(self.kind.trim_start_matches("acp:"));
        match state::SourceKindOps::for_family(&family) {
            Some(SourceKind::Codex) => codex::Reader::before(path, boundary, Some(known)),
            Some(SourceKind::Claude | SourceKind::Vibe) => conversation::FileConversation::before(
                path,
                boundary,
                Some(known),
                conversation::ChatDecoder,
            ),
            None => Err("unsupported history source".into()),
        }
    }

    fn new(kind: &ProviderKind, sid: &ProviderSessionId, created_at: i64) -> Option<Self> {
        let agent = kind.0.strip_prefix("acp:")?;
        let family = AgentFamily::of(agent);
        let source = state::SourceKindOps::for_family(&family)?;
        if !conversation::Files::valid_id(&sid.0) {
            return None;
        }
        Some(Self {
            kind: format!("acp:{}", state::SourceKindOps(&source).id()),
            sid: sid.0.clone(),
            created_at,
        })
    }

    fn for_failed(kind: &ProviderKind, sid: &ProviderSessionId, created_at: i64) -> Option<Self> {
        Self::new(kind, sid, created_at)
    }

    fn read(
        self,
        paths: &SourcePaths,
        cursor: Option<u64>,
        native: NativeReaders,
        hint: Option<PathBuf>,
        known: Option<FileFacts>,
    ) -> Result<conversation::ReadResult, String> {
        let source = state::SourceKindOps::for_family(&AgentFamily::of(
            self.kind.strip_prefix("acp:").unwrap_or_default(),
        ))
        .ok_or("unsupported history source")?;
        let known = known.as_ref();
        let tail = conversation::FileConversation::TAIL_BYTES;
        let read = match source {
            SourceKind::Codex => match hint {
                Some(path) => codex::Reader::conversation_file(&path, cursor, known, tail)?,
                None => codex::Reader::at(&paths.codex).conversation(
                    &self.sid,
                    self.created_at,
                    cursor,
                    known,
                )?,
            },
            SourceKind::Claude => {
                let Some(path) = hint.or(conversation::Files::locate(
                    &paths.claude.join("projects"),
                    &self.sid,
                    false,
                )?) else {
                    return Ok(conversation::ReadResult::empty(cursor));
                };
                conversation::FileConversation::read(
                    &path,
                    cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
            SourceKind::Vibe => {
                let root = std::env::var_os("MISTRAL_VIBE_SESSION_ROOT")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| paths.vibe.join("logs/session"));
                if root.join("unified").join(&self.sid).is_dir() {
                    return vibe::Reader::conversation(&root, &self.sid, &native);
                }
                let Some(path) = hint.or(conversation::Files::locate(&root, &self.sid, true)?)
                else {
                    return Ok(conversation::ReadResult::empty(cursor));
                };
                conversation::FileConversation::read(
                    &path,
                    cursor,
                    known,
                    tail,
                    conversation::ChatDecoder,
                )?
            }
        };
        Ok(read)
    }
}

#[derive(Component, Clone)]
struct SourcePaths {
    codex: PathBuf,
    claude: PathBuf,
    vibe: PathBuf,
}

impl SourcePaths {
    fn current() -> Option<Self> {
        let isolated = std::env::var_os("VMUX_DEMO_ISOLATED")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        if isolated {
            let codex = std::env::var_os("CODEX_HOME").map(PathBuf::from)?;
            let claude = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)?;
            let vibe = std::env::var_os("VIBE_HOME").map(PathBuf::from)?;
            return Some(Self {
                codex,
                claude,
                vibe,
            });
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(Self {
            codex: std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex")),
            claude: std::env::var_os("CLAUDE_CONFIG_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".claude")),
            vibe: std::env::var_os("VIBE_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".vibe")),
        })
    }
}

struct SourcePathsOps<'a>(&'a SourcePaths);

impl SourcePathsOps<'_> {
    fn reader(&self, source: SourceKind, hints: Vec<(String, i64)>) -> Box<dyn Reader> {
        match source {
            SourceKind::Codex => Box::new(codex::Reader::at(&self.0.codex).with_hints(hints)),
            SourceKind::Claude => Box::new(claude::Reader::at(&self.0.claude)),
            SourceKind::Vibe => Box::new(vibe::Reader::at(&self.0.vibe)),
        }
    }

    fn watches(
        &self,
        sources: &HashSet<SourceKind>,
        watch_codex_activity: bool,
        manager: bool,
    ) -> Vec<(PathBuf, bool)> {
        let mut watches = Vec::new();
        if manager && sources.contains(&SourceKind::Codex) {
            watches.push((self.0.codex.clone(), false));
        }
        if sources.contains(&SourceKind::Codex) || watch_codex_activity {
            watches.push((self.0.codex.join("sessions"), true));
        }
        if sources.contains(&SourceKind::Claude) {
            watches.push((self.0.claude.clone(), false));
        }
        if sources.contains(&SourceKind::Vibe) {
            watches.push((self.0.vibe.join("logs/session"), true));
        }
        watches
    }
}

struct SourceChangeDetector<'a>(&'a SourcePaths);

impl SourceChangeDetector<'_> {
    fn resolve_deep(path: &Path) -> PathBuf {
        let mut existing = path.to_path_buf();
        let mut suffix = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name() else {
                return PathIdentity::resolve(path).into_path_buf();
            };
            suffix.push(name.to_os_string());
            if !existing.pop() {
                return PathIdentity::resolve(path).into_path_buf();
            }
        }
        let mut base = PathIdentity::resolve(&existing).into_path_buf();
        for part in suffix.into_iter().rev() {
            base.push(part);
        }
        base
    }

    fn change(&self, kind: FileWatchEventKind, path: &Path) -> Option<SourceChange> {
        let resolved = Self::resolve_deep(path);
        let codex = Self::resolve_deep(&self.0.codex);
        let codex_index = codex.join("session_index.jsonl");
        let codex_sessions = codex.join("sessions");
        let claude = Self::resolve_deep(&self.0.claude);
        let claude_history = claude.join("history.jsonl");
        let vibe = Self::resolve_deep(&self.0.vibe).join("logs/session");
        if resolved == codex || resolved == codex_index {
            return Some(SourceChange::Scan(SourceKind::Codex));
        }
        if resolved == codex_sessions {
            return Some(SourceChange::Scan(SourceKind::Codex));
        }
        if resolved.starts_with(&codex_sessions) {
            if matches!(
                kind,
                FileWatchEventKind::Modified | FileWatchEventKind::Renamed
            ) && path.extension().and_then(|extension| extension.to_str()) == Some("jsonl")
            {
                return Some(SourceChange::CodexActivity(path.to_path_buf()));
            }
            if matches!(
                kind,
                FileWatchEventKind::Created | FileWatchEventKind::Removed
            ) {
                return Some(SourceChange::Scan(SourceKind::Codex));
            }
            return None;
        }
        if Self::codex_state(&resolved, &codex) {
            return Some(SourceChange::CodexArchives);
        }
        if resolved == claude || resolved == claude_history {
            return Some(SourceChange::Scan(SourceKind::Claude));
        }
        if resolved == vibe || resolved.starts_with(&vibe) || vibe.starts_with(&resolved) {
            return Some(SourceChange::Scan(SourceKind::Vibe));
        }
        None
    }

    fn changes(&self, event: &FileWatchEvent) -> Vec<SourceChange> {
        if event.error.is_some()
            || !matches!(
                event.kind,
                FileWatchEventKind::Created
                    | FileWatchEventKind::Modified
                    | FileWatchEventKind::Renamed
                    | FileWatchEventKind::Removed
            )
        {
            return Vec::new();
        }
        event
            .paths
            .iter()
            .filter_map(|path| self.change(event.kind, path))
            .collect()
    }

    fn codex_state(path: &Path, root: &Path) -> bool {
        if path.parent() != Some(root) {
            return false;
        }
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| {
                name.starts_with("state_")
                    && (name.ends_with(".sqlite") || name.ends_with(".sqlite-wal"))
            })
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
    let desired = state::RuntimeOps(&runtime).desired_watches(paths);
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
    for (path, recursive) in desired {
        if kept.contains(&path) {
            continue;
        }
        let file_watch = if recursive {
            FileWatch::recursive(path)
        } else {
            FileWatch::non_recursive(path)
        };
        commands.spawn((Name::new("ACP source watch"), SourceWatch, file_watch));
    }
}

fn request_changed_conversations(
    mut changed: MessageReader<ProviderConversationChanged>,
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
            if !watch_state::ProviderConversationChangedOps(changed).matches(&kind.0, &sid.0) {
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
