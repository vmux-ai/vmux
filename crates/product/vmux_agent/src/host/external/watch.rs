use std::collections::{HashMap, HashSet};
use std::mem;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Entries as ProviderEntries, Entry as CatalogEntry,
    Source as CatalogSource,
};
use vmux_contract::session::surface::{SessionManagerView, SessionView, SessionViews};
use vmux_contract::session::{
    AgentFamily, AgentId, ProviderKind, ProviderSessionId, ProviderSessionKey, RunState, Session,
    SourceUpdatedAt,
};
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::page::PageReady;
use vmux_ecs::watch::{FileWatchBatch, FileWatchEventKind};
use vmux_ecs::{EntityTarget, JobWake};

use super::archive;
use super::catalog::CatalogControl;
use super::codex;
use super::state::{
    ActivationDirty, ConversationFile, ConversationWatchPaths, Runtime, ScanRequested,
    SourceBundle, SourceKind, SourceWatch,
};
use super::watch_state::{
    ConversationTarget, ConversationWatch, ProviderConversationChanged, SourceChange, SourceChanges,
};
use super::{ConversationSource, ExternalPhase, SourcePaths};
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};

pub(super) struct WatchPlugin;

impl Plugin for WatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ActivationPlan>().add_systems(
            Update,
            (
                (mark_activation_dirty, mark_removal_activation_dirty)
                    .in_set(ExternalPhase::MarkDirty),
                (plan_activation, apply_activation)
                    .chain()
                    .in_set(ExternalPhase::Activate),
                forward_events.in_set(ExternalPhase::ForwardEvents),
                watch.in_set(ExternalPhase::Watch),
            ),
        );
    }
}

#[derive(Message)]
struct ActivationPlan {
    sources: HashSet<SourceKind>,
    watch_codex_activity: bool,
    manager: bool,
    conversation_paths: HashSet<(ProviderSessionKey, PathBuf)>,
}

fn plan_activation(
    manager_views: Query<(), (With<SessionManagerView>, With<PageReady>)>,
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
    mut plans: MessageWriter<ActivationPlan>,
) {
    if !dirty.0 {
        return;
    }
    dirty.0 = false;
    let manager = !manager_views.is_empty();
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
            let family = AgentFamily::from(agent);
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
            && ConversationSource::try_from((kind, sid, 0)).is_ok()
            && let (Some(file), Some(RunState::Errored)) = (file, state)
        {
            let paths = watched
                .map(|watched| watched.0.clone())
                .unwrap_or_else(|| vec![file.0.clone()]);
            for path in paths {
                conversation_paths.insert((
                    ProviderSessionKey {
                        kind: kind.clone(),
                        id: sid.clone(),
                    },
                    path,
                ));
            }
        }
    }
    plans.write(ActivationPlan {
        sources,
        watch_codex_activity,
        manager,
        conversation_paths,
    });
}

fn apply_activation(
    mut plans: PopulatedMessageReader<ActivationPlan>,
    mut runtime: Query<(Entity, &mut Runtime, &SourcePaths)>,
    source_entries: Query<(Entity, &SourceKind), With<CatalogSource>>,
    env: Option<Res<AcpEnvConfig>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(plan) = plans.read().last() else {
        return;
    };
    let sources = plan.sources.clone();
    let watch_codex_activity = plan.watch_codex_activity;
    let manager = plan.manager;
    let conversation_paths = plan
        .conversation_paths
        .iter()
        .map(|(session, path)| ConversationTarget {
            session: session.clone(),
            path: path.clone(),
        })
        .collect::<HashSet<_>>();
    if sources.is_empty() && !watch_codex_activity && conversation_paths.is_empty() {
        for (entity, _, _) in &mut runtime {
            commands.entity(entity).despawn();
        }
        return;
    }
    if let Ok((_, mut active, _)) = runtime.single_mut() {
        if let Some(watch) = &mut active.conversation_watch
            && watch.paths != conversation_paths
        {
            let _ = watch.sender.send(conversation_paths.clone());
            watch.paths = conversation_paths;
        }
        if active.sources != sources
            || active.watch_codex_activity != watch_codex_activity
            || active.manager != manager
        {
            let requested = sources
                .difference(&active.sources)
                .copied()
                .collect::<HashSet<_>>();
            active.sources = sources;
            active.watch_codex_activity = watch_codex_activity;
            active.manager = manager;
            active.watches_dirty = true;
            for kind in requested {
                let entity = source_entries
                    .iter()
                    .find(|(_, found)| **found == kind)
                    .map(|(entity, _)| entity)
                    .unwrap_or_else(|| commands.spawn(SourceBundle::from(kind)).id());
                commands
                    .entity(entity)
                    .insert((ScanRequested, CatalogCapability::Pending));
            }
        }
        return;
    }
    let env = env
        .as_deref()
        .cloned()
        .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
    let Ok(paths) = SourcePaths::try_from(&env) else {
        return;
    };
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let (sender, receiver) = match wake {
        Some(waker) => ChannelSender::unbounded_with_waker(waker),
        None => ChannelSender::unbounded(),
    };
    let mut conversation_watch = ConversationWatch::from(sender);
    if !conversation_paths.is_empty() {
        let _ = conversation_watch.sender.send(conversation_paths.clone());
        conversation_watch.paths = conversation_paths;
    }
    let active = Runtime {
        conversation_rx: receiver,
        pending_changes: SourceChanges::default(),
        watched: HashMap::new(),
        watches_dirty: true,
        sources: sources.clone(),
        watch_codex_activity,
        manager,
        conversation_watch: Some(conversation_watch),
    };
    commands.spawn((Name::new("ACP provider session catalog"), active, paths));
    for kind in sources {
        let entity = source_entries
            .iter()
            .find(|(_, found)| **found == kind)
            .map(|(entity, _)| entity)
            .unwrap_or_else(|| commands.spawn(SourceBundle::from(kind)).id());
        commands
            .entity(entity)
            .insert((ScanRequested, CatalogCapability::Pending));
    }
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
                runtime.pending_changes.scans.insert(source);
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
            match source_change {
                SourceChange::Scan(source) => {
                    runtime.pending_changes.scans.insert(source);
                }
                SourceChange::CodexActivity(path) => {
                    runtime.pending_changes.codex_activity.insert(path);
                }
                SourceChange::ConversationActivity(session, revision) => {
                    runtime
                        .pending_changes
                        .conversations
                        .entry(session)
                        .and_modify(|current| *current = (*current).max(revision))
                        .or_insert(revision);
                }
                SourceChange::CodexArchives => runtime.pending_changes.codex_archives = true,
            }
        }
    }
}

fn watch(
    runtime: Single<(Entity, &mut Runtime)>,
    source_entries: Query<(Entity, &SourceKind), With<CatalogSource>>,
    mut entries: Query<(&ProviderSessionId, &AgentId, &mut SourceUpdatedAt), With<CatalogEntry>>,
    mut catalogs: Single<&mut CatalogControl>,
    mut conversations: MessageWriter<ProviderConversationChanged>,
    mut commands: Commands,
) {
    let (_, mut runtime) = runtime.into_inner();
    let mut changes = mem::take(&mut runtime.pending_changes);
    while let Some(received) = runtime.conversation_rx.try_recv() {
        match received {
            SourceChange::Scan(source) => {
                changes.scans.insert(source);
            }
            SourceChange::CodexActivity(path) => {
                changes.codex_activity.insert(path);
            }
            SourceChange::ConversationActivity(session, revision) => {
                changes
                    .conversations
                    .entry(session)
                    .and_modify(|current| *current = (*current).max(revision))
                    .or_insert(revision);
            }
            SourceChange::CodexArchives => changes.codex_archives = true,
        }
    }
    if bool::from(&changes) {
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
            .or_insert_with(|| commands.spawn(SourceBundle::from(SourceKind::Codex)).id());
        commands.entity(entity).insert(archive::RefreshRequested);
    }
    runtime.watches_dirty = true;
    for path in changes.codex_activity {
        let Ok(activity) = codex::RolloutActivity::try_from(path.as_path()) else {
            continue;
        };
        conversations.write(ProviderConversationChanged::from(&activity));
        let mut refreshed = false;
        for (id, agent, mut updated_at) in &mut entries {
            if id.0 == activity.sid
                && AgentFamily::from(agent.0.as_str()) == AgentFamily::from(SourceKind::Codex)
            {
                let next = updated_at.0.max(activity.updated_at.0);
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
            .or_insert_with(|| commands.spawn(SourceBundle::from(source)).id());
        commands
            .entity(entity)
            .insert((ScanRequested, CatalogCapability::Pending));
    }
}
