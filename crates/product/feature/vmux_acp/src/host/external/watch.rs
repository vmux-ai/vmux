use std::collections::{HashMap, HashSet};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Entries as ProviderEntries, Source as CatalogSource,
};
use vmux_contract::session::surface::{SessionManagerView, SessionView, SessionViews};
use vmux_contract::session::{
    AgentFamily, AgentId, ProviderKind, ProviderSessionId, ProviderSessionKey, RunState, Session,
    SourceUpdatedAt,
};
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::page::{Activity, PageReady};
use vmux_ecs::watch::{FileWatchBatch, FileWatchEventKind};
use vmux_ecs::{EntityTarget, JobWake};

use super::archive;
use super::catalog::CatalogControl;
use super::codex;
use super::state::{
    ActivationDirty, ConversationFile, ConversationWatchPaths, Runtime, ScanRequested, SourceKind,
    SourceWatch,
};
use super::watch_state::{
    ConversationTarget, ConversationWatch, ProviderConversationChanged, SourceChange, SourceChanges,
};
use super::{ConversationSource, ExternalPhase, SourcePaths};
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};

pub(super) struct WatchPlugin;

impl Plugin for WatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (mark_activation_dirty, mark_removal_activation_dirty)
                    .in_set(ExternalPhase::MarkDirty),
                activate.in_set(ExternalPhase::Activate),
                forward_events.in_set(ExternalPhase::ForwardEvents),
                watch.in_set(ExternalPhase::Watch),
            ),
        );
    }
}

#[derive(SystemParam)]
struct RuntimeActivation<'w, 's> {
    runtime: Query<'w, 's, (Entity, &'static mut Runtime, &'static SourcePaths)>,
    source_entries: Query<'w, 's, (Entity, &'static SourceKind), With<CatalogSource>>,
    env: Option<Res<'w, AcpEnvConfig>>,
    wake: Option<Res<'w, JobWake>>,
    commands: Commands<'w, 's>,
}

impl RuntimeActivation<'_, '_> {
    fn queue_source(&mut self, kind: SourceKind) {
        let entity = self
            .source_entries
            .iter()
            .find(|(_, found)| **found == kind)
            .map(|(entity, _)| entity)
            .unwrap_or_else(|| self.commands.spawn(kind.bundle()).id());
        self.commands
            .entity(entity)
            .insert((ScanRequested, CatalogCapability::Pending));
    }

    fn apply(
        &mut self,
        sources: HashSet<SourceKind>,
        watch_codex_activity: bool,
        manager: bool,
        conversation_paths: HashSet<ConversationTarget>,
    ) {
        if sources.is_empty() && !watch_codex_activity && conversation_paths.is_empty() {
            for (entity, _, _) in &mut self.runtime {
                self.commands.entity(entity).despawn();
            }
            return;
        }
        if let Ok((_, mut runtime, _)) = self.runtime.single_mut() {
            if let Some(watch) = &mut runtime.conversation_watch {
                watch.set_paths(conversation_paths);
            }
            if runtime.sources != sources
                || runtime.watch_codex_activity != watch_codex_activity
                || runtime.manager != manager
            {
                let requested = sources
                    .difference(&runtime.sources)
                    .copied()
                    .collect::<HashSet<_>>();
                runtime.sources = sources;
                runtime.watch_codex_activity = watch_codex_activity;
                runtime.manager = manager;
                runtime.watches_dirty = true;
                for source in requested {
                    self.queue_source(source);
                }
            }
            return;
        }
        let env = self
            .env
            .as_deref()
            .cloned()
            .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
        let Ok(paths) = SourcePaths::try_from(&env) else {
            return;
        };
        let wake = self.wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let (sender, receiver) = match wake {
            Some(waker) => ChannelSender::unbounded_with_waker(waker),
            None => ChannelSender::unbounded(),
        };
        let mut conversation_watch = ConversationWatch::start(sender);
        conversation_watch.set_paths(conversation_paths);
        let runtime = Runtime {
            conversation_rx: receiver,
            pending_changes: SourceChanges::default(),
            watched: HashMap::new(),
            watches_dirty: true,
            sources: sources.clone(),
            watch_codex_activity,
            manager,
            conversation_watch: Some(conversation_watch),
        };
        self.commands
            .spawn((Name::new("ACP provider session catalog"), runtime, paths));
        for source in sources {
            self.queue_source(source);
        }
    }
}

fn activate(
    manager_activity: Activity<SessionManagerView>,
    acp: ProviderEntries,
    view_targets: SessionViews,
    views: Query<(Entity, Has<PageReady>), With<SessionView>>,
    sessions: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            Option<&ConversationFile>,
            Option<&RunState>,
            Option<&ConversationWatchPaths>,
        ),
        With<Session>,
    >,
    mut dirty: Single<&mut ActivationDirty>,
    mut activation: RuntimeActivation,
) {
    if !dirty.0 {
        return;
    }
    dirty.0 = false;
    let manager = Activity::present(manager_activity);
    let session = views.iter().any(|(_, ready)| ready);
    let available = SourceKind::ALL
        .into_iter()
        .filter(|source| acp.allows_fallback(&AgentFamily::from(*source)))
        .collect::<HashSet<_>>();
    let codex_family = AgentFamily::from(SourceKind::Codex);
    let viewed = if session {
        views
            .iter()
            .filter_map(|(view, _)| view_targets.session(view))
            .collect::<HashSet<_>>()
    } else {
        HashSet::new()
    };
    let mut watch_codex_activity = manager;
    let mut sources = if manager {
        available.clone()
    } else {
        HashSet::new()
    };
    let mut conversation_paths = HashSet::new();
    for (entity, kind, sid, file, state, watched) in &sessions {
        if !manager && let Some(agent) = kind.0.strip_prefix("acp:") {
            let family = AgentFamily::of(agent);
            if viewed.contains(&entity) && family == codex_family {
                watch_codex_activity = true;
            }
            if let Ok(source) = SourceKind::try_from(&family)
                && available.contains(&source)
            {
                sources.insert(source);
            }
        }
        if viewed.contains(&entity)
            && ConversationSource::new(kind, sid, 0).is_some()
            && let (Some(file), Some(RunState::Errored)) = (file, state)
        {
            let paths = watched
                .map(|watched| watched.0.clone())
                .unwrap_or_else(|| vec![file.0.clone()]);
            for path in paths {
                conversation_paths.insert(ConversationTarget {
                    session: ProviderSessionKey::new(kind.clone(), sid.clone()),
                    path,
                });
            }
        }
    }
    activation.apply(sources, watch_codex_activity, manager, conversation_paths);
}

fn mark_activation_dirty(
    mut acp: ProviderEntries,
    managers: Query<
        (),
        (
            With<SessionManagerView>,
            Or<(Added<SessionManagerView>, Added<PageReady>)>,
        ),
    >,
    views: Query<
        (),
        (
            With<SessionView>,
            Or<(Added<SessionView>, Added<PageReady>, Changed<ChildOf>)>,
        ),
    >,
    sessions: Query<
        (),
        (
            With<Session>,
            Or<(
                Added<Session>,
                Added<ProviderKind>,
                Changed<ProviderKind>,
                Changed<RunState>,
                Changed<ConversationFile>,
                Changed<ConversationWatchPaths>,
            )>,
        ),
    >,
    targets: Query<(), Changed<EntityTarget<Session>>>,
    mut dirty: Single<&mut ActivationDirty>,
) {
    let changed = acp.is_changed()
        || !managers.is_empty()
        || !views.is_empty()
        || !sessions.is_empty()
        || !targets.is_empty();
    if changed {
        dirty.0 = true;
    }
}

fn mark_removal_activation_dirty(
    mut removed_managers: RemovedComponents<SessionManagerView>,
    mut removed_views: RemovedComponents<SessionView>,
    mut removed_ready: RemovedComponents<PageReady>,
    mut removed_sessions: RemovedComponents<Session>,
    mut removed_providers: RemovedComponents<ProviderKind>,
    mut removed_targets: RemovedComponents<EntityTarget<Session>>,
    mut dirty: Single<&mut ActivationDirty>,
) {
    let manager_removed = removed_managers.read().count() > 0;
    let view_removed = removed_views.read().count() > 0;
    let ready_removed = removed_ready.read().count() > 0;
    let session_removed = removed_sessions.read().count() > 0;
    let provider_removed = removed_providers.read().count() > 0;
    let target_removed = removed_targets.read().count() > 0;
    if manager_removed
        || view_removed
        || ready_removed
        || session_removed
        || provider_removed
        || target_removed
    {
        dirty.0 = true;
    }
}

fn forward_events(
    mut batches: PopulatedMessageReader<FileWatchBatch>,
    watches: Query<(), With<SourceWatch>>,
    mut runtime: Query<(&mut Runtime, &SourcePaths)>,
) {
    let Ok((mut runtime, paths)) = runtime.single_mut() else {
        batches.clear();
        return;
    };
    for batch in batches.read() {
        if !watches.contains(batch.watcher) {
            continue;
        }
        if batch.need_rescan {
            runtime.watches_dirty = true;
            for source in runtime.sources.clone() {
                runtime.pending_changes.insert(SourceChange::Scan(source));
            }
        }
        for (path, kind) in &batch.changes {
            if !matches!(
                kind,
                FileWatchEventKind::Created
                    | FileWatchEventKind::Modified
                    | FileWatchEventKind::Renamed
                    | FileWatchEventKind::Removed
            ) {
                continue;
            }
            let Ok(source_change) = SourceChange::try_from((paths, *kind, path.as_path())) else {
                continue;
            };
            if matches!(
                kind,
                FileWatchEventKind::Created
                    | FileWatchEventKind::Removed
                    | FileWatchEventKind::Renamed
            ) {
                runtime.watches_dirty = true;
            }
            runtime.pending_changes.insert(source_change);
        }
    }
}

fn watch(
    runtime: Single<(Entity, &mut Runtime)>,
    source_entries: Query<(Entity, &SourceKind), With<CatalogSource>>,
    mut entries: Query<
        (&ProviderSessionId, &AgentId, &mut SourceUpdatedAt),
        With<vmux_contract::session::provider::Entry>,
    >,
    mut catalogs: Single<&mut CatalogControl>,
    mut conversations: MessageWriter<ProviderConversationChanged>,
    mut commands: Commands,
) {
    let (_, mut runtime) = runtime.into_inner();
    let mut changes = std::mem::take(&mut runtime.pending_changes);
    while let Some(received) = runtime.conversation_rx.try_recv() {
        changes.insert(received);
    }
    if changes.is_empty() {
        return;
    }
    for (session, updated_at) in changes.conversations.drain() {
        conversations.write(ProviderConversationChanged {
            session,
            updated_at,
        });
    }
    changes
        .scans
        .retain(|source| runtime.sources.contains(source));
    if !runtime.sources.contains(&SourceKind::Codex) && !runtime.watch_codex_activity {
        changes.codex_activity.clear();
    }
    if changes.scans.contains(&SourceKind::Codex) {
        changes.codex_archives = false;
    }
    let mut spawned: HashMap<SourceKind, Entity> = source_entries
        .iter()
        .map(|(entity, kind)| (*kind, entity))
        .collect();
    if changes.codex_archives && runtime.manager && runtime.sources.contains(&SourceKind::Codex) {
        let entity = *spawned
            .entry(SourceKind::Codex)
            .or_insert_with(|| commands.spawn(SourceKind::Codex.bundle()).id());
        commands.entity(entity).insert(archive::RefreshRequested);
    }
    runtime.watches_dirty = true;
    for path in changes.codex_activity {
        let Some(activity) = codex::RolloutActivity::read(&path) else {
            continue;
        };
        conversations.write(ProviderConversationChanged::codex(&activity));
        let mut refreshed = false;
        for (id, agent, mut updated_at) in &mut entries {
            if id.0 == activity.sid()
                && AgentFamily::of(&agent.0) == AgentFamily::from(SourceKind::Codex)
            {
                let next = updated_at.0.max(activity.updated_at().0);
                if updated_at.0 != next {
                    updated_at.0 = next;
                }
                refreshed = true;
            }
        }
        if !refreshed {
            if runtime.watch_codex_activity {
                catalogs.refresh = true;
            }
            if runtime.sources.contains(&SourceKind::Codex) {
                changes.scans.insert(SourceKind::Codex);
            }
        }
    }
    if changes.scans.is_empty() {
        return;
    }
    for source in changes.scans {
        let entity = *spawned
            .entry(source)
            .or_insert_with(|| commands.spawn(source.bundle()).id());
        commands
            .entity(entity)
            .insert((ScanRequested, CatalogCapability::Pending));
    }
}
