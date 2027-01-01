use std::collections::{HashMap, HashSet};
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Discovery as CatalogDiscovery, Entries as ProviderEntries,
    Entry, Generation as CatalogGeneration, Origin as CatalogOrigin, Read as CatalogRead,
    Received as CatalogReceived, Source as CatalogSource, Started as CatalogReadStarted,
};
use vmux_contract::session::{
    AgentFamily, AgentId, ArchiveRequest, ArchiveState, ProviderArchive, ProviderKind,
    ProviderSession, ProviderSessionId, Session, SessionDuplicate, SessionId, SourceUpdatedAt,
};
use vmux_ecs::{ArchivedAt, CreatedAt, EntityTarget, JobWake};
use vmux_job::{Lane, WorkerRuntime, WorkerTask};

use super::catalog::{CATALOG_CONCURRENCY, CatalogControl};
use super::state::{
    ConversationRefreshRequested, ConversationRevision, Runtime, ScanRequested, ScanTask,
    SourceKind,
};
use super::{ConversationSource, ExternalPhase, SourcePaths};
use crate::AcpSessionId;

pub(super) struct ScanPlugin;

impl Plugin for ScanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                cancel.in_set(ExternalPhase::CancelScans),
                finish.in_set(ExternalPhase::Finish),
                scan.in_set(ExternalPhase::Scan),
                (complete_discovery, associate)
                    .chain()
                    .in_set(ExternalPhase::Discovery),
                request_conversation_refreshes.in_set(ExternalPhase::RefreshConversations),
            ),
        );
    }
}

fn cancel(
    runtimes: Query<&Runtime>,
    sources: Populated<
        (
            Entity,
            &SourceKind,
            Option<&EntityTarget<CatalogRead>>,
            Option<&vmux_ecs::OperationError>,
        ),
        With<ScanRequested>,
    >,
    entries: Query<&ChildOf, With<Entry>>,
    mut commands: Commands,
) {
    for (source, kind, target, error) in &sources {
        if runtimes
            .iter()
            .any(|runtime| runtime.sources.contains(kind))
        {
            continue;
        }
        commands.entity(source).remove::<ScanRequested>();
        if target.is_none() {
            let capability = if error.is_some() {
                CatalogCapability::Failed
            } else if entries.iter().any(|parent| parent.parent() == source) {
                CatalogCapability::Supported
            } else {
                CatalogCapability::Unprobed
            };
            commands.entity(source).insert(capability);
        }
    }
}

fn scan(
    runtime: Single<(Entity, &Runtime, &SourcePaths)>,
    entries: ProviderEntries,
    sources: Query<
        (Entity, &SourceKind, &CatalogGeneration),
        (With<CatalogSource>, With<ScanRequested>),
    >,
    reads: Query<&ChildOf, With<ScanTask>>,
    workers: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let (runtime_entity, runtime, paths) = runtime.into_inner();
    let mut active = HashSet::new();
    for parent in &reads {
        active.insert(parent.parent());
    }
    let mut available = CATALOG_CONCURRENCY.saturating_sub(active.len());
    for kind in SourceKind::ALL {
        if available == 0 {
            break;
        }
        let Some((source, _, generation)) = sources
            .iter()
            .find(|(_, source_kind, _)| **source_kind == kind)
        else {
            continue;
        };
        if !runtime.sources.contains(&kind) {
            commands.entity(source).remove::<ScanRequested>();
            continue;
        }
        if active.contains(&source) {
            continue;
        }
        let Some(generation) = generation.0.checked_add(1) else {
            commands.entity(source).insert(CatalogCapability::Failed);
            if let Ok(error) =
                vmux_ecs::OperationError::try_from("native catalog generation exhausted")
            {
                commands.entity(source).insert(error);
            }
            commands.entity(source).remove::<ScanRequested>();
            continue;
        };
        let mut hints = Vec::new();
        for entry in entries.from_origin(CatalogOrigin::Native) {
            if AgentFamily::from(entry.agent.0.as_str()) == AgentFamily::from(kind)
                && entry.created_at.0 != 0
            {
                hints.push((entry.id.0.clone(), entry.created_at.0));
            }
        }
        let started_at = Instant::now();
        let waker = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = match kind {
            SourceKind::Codex => {
                let reader = super::codex::Reader::from((paths.codex.as_path(), hints));
                WorkerTask::try_from((&workers.0, Lane::Short, waker, move || {
                    Vec::<ProviderSession>::try_from(&reader)
                }))
                .ok()
            }
            SourceKind::Claude => {
                let reader = super::claude::Reader::from(paths.claude.as_path());
                WorkerTask::try_from((&workers.0, Lane::Short, waker, move || {
                    Vec::<ProviderSession>::try_from(&reader)
                }))
                .ok()
            }
            SourceKind::Vibe => {
                let reader = super::vibe::Reader::from(paths.vibe.as_path());
                WorkerTask::try_from((&workers.0, Lane::Short, waker, move || {
                    Vec::<ProviderSession>::try_from(&reader)
                }))
                .ok()
            }
        };
        let Some(task) = task else {
            continue;
        };
        let operation = commands
            .spawn((
                CatalogRead {
                    generation,
                    wire_id: 0,
                },
                CatalogReadStarted(started_at),
                ScanTask { task },
                vmux_ecs::OperationBundle::named("provider catalog").running(),
                EntityTarget::<Runtime>::new(runtime_entity),
                ChildOf(source),
            ))
            .id();
        commands.entity(source).insert((
            CatalogGeneration(generation),
            CatalogCapability::Pending,
            EntityTarget::<CatalogRead>::new(operation),
        ));
        commands.entity(source).remove::<ScanRequested>();
        available -= 1;
    }
}

fn finish(
    mut tasks: Populated<(Entity, &ChildOf, &EntityTarget<Runtime>, &mut ScanTask)>,
    runtimes: Query<(), With<Runtime>>,
    sources: Query<Option<&EntityTarget<CatalogRead>>, With<CatalogSource>>,
    mut received: MessageWriter<CatalogReceived>,
    mut commands: Commands,
) {
    for (operation, parent, runtime, mut task) in &mut tasks {
        if !runtimes.contains(Entity::from(*runtime)) {
            commands
                .entity(operation)
                .insert(vmux_ecs::OperationState::Canceled)
                .remove::<ScanTask>();
            if sources
                .get(parent.parent())
                .is_ok_and(|target| target.is_some_and(|target| Entity::from(*target) == operation))
            {
                commands
                    .entity(parent.parent())
                    .insert(CatalogCapability::Failed)
                    .remove::<EntityTarget<CatalogRead>>();
            }
            continue;
        }
        let Some(result) = task.task.next() else {
            continue;
        };
        let result = match result {
            Ok(result) => result,
            Err(_) => Err("provider catalog worker panicked".into()),
        };
        received.write(CatalogReceived {
            operation,
            supported: true,
            result,
        });
        commands.entity(operation).remove::<ScanTask>();
    }
}

fn complete_discovery(
    control: Single<&CatalogControl>,
    mut discovery: Single<&mut CatalogDiscovery>,
) {
    if control.active && !discovery.complete {
        discovery.complete = true;
    }
}

fn associate(
    entries: ProviderEntries,
    sessions: Populated<
        (
            Entity,
            &AgentId,
            &AcpSessionId,
            &Name,
            &vmux_ecs::Cwd,
            &CreatedAt,
        ),
        (With<Session>, Without<ProviderSessionId>),
    >,
    mut commands: Commands,
) {
    for (entity, agent, resume, name, cwd, created_at) in &sessions {
        let cwd = cwd.0.to_string_lossy();
        let Some(source) =
            entries.association(&agent.0, &resume.0, name.as_str(), &cwd, created_at.0)
        else {
            continue;
        };
        commands
            .entity(entity)
            .insert((source.kind.clone(), source.id.clone()));
    }
}

fn request_conversation_refreshes(
    mut acp: ProviderEntries,
    archive_overrides: Query<
        (
            &ProviderKind,
            &ProviderSessionId,
            &SourceUpdatedAt,
            Option<&ArchivedAt>,
        ),
        With<ProviderArchive>,
    >,
    mut sessions: Query<
        (
            Entity,
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &mut vmux_ecs::LastActivatedAt,
            Option<&ArchivedAt>,
            Option<&ConversationRevision>,
            Option<&mut ConversationRefreshRequested>,
        ),
        (With<Session>, Without<SessionDuplicate>),
    >,
    mut archive_requests: MessageWriter<ArchiveRequest>,
    mut commands: Commands,
) {
    if !acp.is_changed() {
        return;
    }
    let mut archive_overrides_by_session = HashMap::new();
    for (kind, sid, source_updated_at, archived_at) in &archive_overrides {
        archive_overrides_by_session.insert(
            (kind.0.as_str(), sid.0.as_str()),
            (
                source_updated_at.0,
                archived_at.map(|archived_at| archived_at.0),
            ),
        );
    }
    for (
        session,
        session_id,
        kind,
        provider_sid,
        mut activated_at,
        archived_at,
        revision,
        requested,
    ) in &mut sessions
    {
        let Some(source) = acp.get(&kind.0, &provider_sid.0) else {
            continue;
        };
        let source_created_at = source.created_at.0;
        let source_updated_at = source.updated_at.0;
        let source_archive = source
            .archive_observed_at
            .map(|at| match source.archived_at {
                Some(_) => ArchiveState::Archived(at.0),
                None => ArchiveState::Active(at.0),
            });
        let archive_override =
            archive_overrides_by_session.get(&(kind.0.as_str(), provider_sid.0.as_str()));
        let archive = match archive_override {
            Some((source_updated_at, override_archived_at))
                if source_archive
                    .is_none_or(|archive| *source_updated_at >= i64::from(archive)) =>
            {
                Some(match override_archived_at {
                    Some(archived_at) => ArchiveState::Archived(*archived_at),
                    None => ArchiveState::Active(*source_updated_at),
                })
            }
            _ => source_archive,
        };
        match archive {
            Some(ArchiveState::Archived(at))
                if archived_at.is_none_or(|current| at.max(1) > current.0) =>
            {
                archive_requests.write(ArchiveRequest {
                    id: session_id.clone(),
                    archived_at: Some(at),
                });
            }
            Some(ArchiveState::Active(at)) if archived_at.is_some_and(|current| at > current.0) => {
                archive_requests.write(ArchiveRequest {
                    id: session_id.clone(),
                    archived_at: None,
                });
            }
            _ => {}
        }
        if activated_at.0 < source_updated_at {
            activated_at.0 = source_updated_at;
        }
        if ConversationSource::try_from((kind, provider_sid, source_created_at)).is_err()
            || revision.is_some_and(|revision| revision.0 >= source_updated_at)
        {
            continue;
        }
        if let Some(mut requested) = requested {
            requested.0 = requested.0.max(source_updated_at);
        } else {
            commands
                .entity(session)
                .insert(ConversationRefreshRequested(source_updated_at));
        }
    }
}
