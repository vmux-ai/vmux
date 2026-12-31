use std::collections::HashMap;
use std::mem;
use std::path::PathBuf;
use std::time::Instant;

use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    ArchivedAt, CreatedAt, Cwd, Description, EntityTarget, EntityTargetOps, OperationError,
    OperationState,
};
use vmux_store::Save;

#[cfg(feature = "app")]
use super::NativeContext;
use super::{
    ArchiveObservedAt, ArchiveRead, ArchiveWrite, ArchiveWritten, ArchiveWrittenAt,
    ArchivesReceived, Capability, ConversationTitle, Entry, Generation, IngestSet, LastPrompt,
    Origin, Prepared, Read, Received, Source, Started,
};
use crate::{
    AgentFamily, AgentId, ArchiveState, ProviderKind, ProviderSession, ProviderSessionId,
    SourceUpdatedAt,
};

pub(super) struct IngestPlugin;

impl BevyPlugin for IngestPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<Received>()
            .add_message::<ArchivesReceived>()
            .add_message::<ArchiveWritten>()
            .add_observer(read)
            .add_observer(upsert_entry)
            .add_observer(observe_archive)
            .add_observer(archive)
            .add_observer(written)
            .add_systems(
                Update,
                (receive, receive_archives, receive_writes)
                    .chain()
                    .in_set(Prepared),
            )
            .add_systems(
                Update,
                (receive, receive_archives, receive_writes)
                    .chain()
                    .in_set(IngestSet),
            );
    }
}

#[derive(Event)]
struct UpsertProviderEntry {
    existing: Option<Entity>,
    source: Entity,
    agent: AgentId,
    entry: ProviderSession,
    native: bool,
    archives_current: bool,
}

#[derive(EntityEvent)]
struct ObserveEntryArchive {
    #[event_target]
    entity: Entity,
    state: ArchiveState,
}

fn upsert_entry(
    event: On<UpsertProviderEntry>,
    metadata: Query<
        (
            Option<&Cwd>,
            Option<&CreatedAt>,
            Option<&SourceUpdatedAt>,
            Option<&ArchiveObservedAt>,
        ),
        With<Entry>,
    >,
    mut commands: Commands,
) {
    let entity = match event.existing {
        Some(entity) => entity,
        None => commands.spawn((Entry, ChildOf(event.source))).id(),
    };
    let (cwd, created_at, updated_at, _) = metadata.get(entity).unwrap_or((None, None, None, None));
    let entry = &event.entry;
    let cwd = if event.native && entry.cwd.is_empty() {
        cwd.cloned().unwrap_or_default()
    } else {
        Cwd(PathBuf::from(&entry.cwd))
    };
    let created_at = if event.native && entry.created_at == 0 {
        created_at.copied().unwrap_or_default()
    } else {
        CreatedAt(entry.created_at)
    };
    let updated_at = if event.native {
        updated_at.map_or(entry.updated_at, |old| old.0.max(entry.updated_at))
    } else {
        entry.updated_at
    };
    commands.entity(entity).insert((
        ProviderKind(entry.kind.clone()),
        ProviderSessionId(entry.sid.clone()),
        event.agent.clone(),
        Name::new(entry.name.clone()),
        Description(entry.description.clone()),
        cwd,
        created_at,
        SourceUpdatedAt(updated_at),
        ConversationTitle(entry.conversation_title.clone()),
        LastPrompt(entry.last_prompt.clone()),
    ));
    if event.archives_current
        && let Some(archive) = entry.archive
    {
        commands.trigger(ObserveEntryArchive {
            entity,
            state: archive,
        });
    }
    commands.entity(entity).remove::<Save>();
}

fn observe_archive(
    event: On<ObserveEntryArchive>,
    observed: Query<&ArchiveObservedAt, With<Entry>>,
    mut commands: Commands,
) {
    if observed
        .get(event.entity)
        .is_ok_and(|old| old.0 > i64::from(event.state))
    {
        return;
    }
    commands
        .entity(event.entity)
        .insert(ArchiveObservedAt(i64::from(event.state)));
    match event.state {
        ArchiveState::Active(_) => {
            commands.entity(event.entity).remove::<ArchivedAt>();
        }
        ArchiveState::Archived(at) => {
            commands.entity(event.entity).insert(ArchivedAt(at));
        }
    }
}

fn receive(mut received: ResMut<Messages<Received>>, mut commands: Commands) {
    for received in received.drain() {
        commands.trigger(received);
    }
}

fn read(
    mut receipt: On<Received>,
    mut operations: Query<(&Read, &ChildOf, &mut OperationState, Option<&Started>)>,
    sources: Query<
        (
            Option<&Generation>,
            Option<&Origin>,
            Option<&AgentId>,
            Option<&ArchiveWrittenAt>,
            Option<&EntityTarget<Read>>,
            Option<&Children>,
        ),
        With<Source>,
    >,
    keys: Query<(Option<&ProviderKind>, Option<&ProviderSessionId>), With<Entry>>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    let Ok((read, parent, mut state, started)) = operations.get_mut(receipt.operation) else {
        return;
    };
    if !matches!(*state, OperationState::Pending | OperationState::Running) {
        return;
    }
    let source = parent.parent();
    let Ok((found, origin, agent, written, target, children)) = sources.get(source) else {
        *state = OperationState::Canceled;
        return;
    };
    let targeted = target.is_some_and(|t| EntityTargetOps(*t).entity() == receipt.operation);
    if !targeted || !found.is_some_and(|g| g.0 == read.generation) {
        *state = OperationState::Canceled;
        if targeted {
            commands
                .entity(source)
                .insert(Capability::Failed)
                .remove::<EntityTarget<Read>>();
        }
        return;
    }
    let incoming = match mem::replace(&mut receipt.result, Ok(Vec::new())) {
        Ok(entries) => entries,
        Err(error) => {
            if let Ok(error) = OperationError::try_from(error) {
                commands.entity(receipt.operation).insert(error.clone());
                commands.entity(source).insert(error);
            }
            commands
                .entity(source)
                .insert(Capability::Failed)
                .remove::<EntityTarget<Read>>();
            *state = OperationState::Failed;
            return;
        }
    };
    let Some(agent) = agent else {
        return;
    };
    let native = origin == Some(&Origin::Native);
    let archives_current = started.zip(written).is_none_or(|(r, w)| r.0 >= w.0);
    let mut current = HashMap::new();
    if let Some(children) = children {
        for child in children.iter() {
            if let Ok((Some(kind), Some(id))) = keys.get(child) {
                current.insert((kind.0.clone(), id.0.clone()), child);
            }
        }
    }
    let mut selected = HashMap::<(String, String), usize>::new();
    if receipt.supported {
        for (position, entry) in incoming.iter().enumerate() {
            if entry.sid.trim().is_empty() || entry.kind.trim().is_empty() {
                continue;
            }
            let key = (entry.kind.clone(), entry.sid.clone());
            if selected
                .get(&key)
                .is_some_and(|previous| incoming[*previous].updated_at > entry.updated_at)
            {
                continue;
            }
            selected.insert(key, position);
        }
    }
    for (key, position) in selected {
        commands.trigger(UpsertProviderEntry {
            existing: current.remove(&key),
            source,
            agent: agent.clone(),
            entry: incoming[position].clone(),
            native,
            archives_current,
        });
    }
    for (_, entity) in current {
        commands.entity(entity).despawn();
    }
    commands
        .entity(source)
        .insert(if receipt.supported {
            Capability::Supported
        } else {
            Capability::Unsupported
        })
        .remove::<EntityTarget<Read>>()
        .remove::<OperationError>();
    *state = OperationState::Succeeded;
    commands
        .entity(receipt.operation)
        .remove::<OperationError>();
}

fn receive_archives(mut received: ResMut<Messages<ArchivesReceived>>, mut commands: Commands) {
    for received in received.drain() {
        commands.trigger(received);
    }
}

fn archive(
    mut receipt: On<ArchivesReceived>,
    mut operations: Query<(
        &ArchiveRead,
        &EntityTarget<Source>,
        &mut OperationState,
        Option<&Started>,
    )>,
    sources: Query<
        (
            Option<&Generation>,
            Option<&AgentId>,
            Option<&ArchiveWrittenAt>,
            Option<&EntityTarget<ArchiveRead>>,
        ),
        With<Source>,
    >,
    entries: Query<(Entity, &AgentId, &ProviderSessionId), With<Entry>>,
    mut commands: Commands,
    #[cfg(feature = "app")] contexts: Query<Option<&NativeContext>>,
    #[cfg(feature = "app")] profiles: Query<vmux_profile::ActiveProfileQuery>,
) {
    let receipt = receipt.event_mut();
    let Ok((read, parent, mut state, started)) = operations.get_mut(receipt.operation) else {
        return;
    };
    if *state != OperationState::Running {
        return;
    }
    commands
        .entity(receipt.operation)
        .remove::<vmux_ecs::OperationRetained>();
    let source = EntityTargetOps(*parent).entity();
    let source_target = sources
        .get(source)
        .ok()
        .and_then(|(_, _, _, target)| target);
    #[cfg(feature = "app")]
    if contexts
        .get(receipt.operation)
        .ok()
        .flatten()
        .is_some_and(|context| {
            let current = profiles.single().ok();
            !(*context
                == super::types::NativeContext::capture(
                    current.as_ref().map(|profile| profile.entity),
                    current.as_ref().map(|profile| &profile.profile.0),
                    current.as_ref().map(|profile| &profile.directories.0),
                ))
        })
    {
        *state = OperationState::Canceled;
        if source_target
            .is_some_and(|target| EntityTargetOps(*target).entity() == receipt.operation)
        {
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
        }
        return;
    }
    let current_archive = sources.get(source).is_ok_and(|(found, _, _, target)| {
        found.is_some_and(|found| found.0 == read.generation)
            && target.is_some_and(|t| EntityTargetOps(*t).entity() == receipt.operation)
    });
    if !current_archive {
        *state = OperationState::Canceled;
        if source_target
            .is_some_and(|target| EntityTargetOps(*target).entity() == receipt.operation)
        {
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
        }
        return;
    }
    let archives = match mem::replace(&mut receipt.result, Ok(None)) {
        Ok(archives) => archives,
        Err(error) => {
            if let Ok(error) = OperationError::try_from(error) {
                commands.entity(receipt.operation).insert(error);
            }
            *state = OperationState::Failed;
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
            return;
        }
    };
    let Ok((_, agent, written, _)) = sources.get(source) else {
        *state = OperationState::Canceled;
        return;
    };
    let current = match (started, written) {
        (Some(read), Some(written)) => read.0 >= written.0,
        _ => true,
    };
    if current && let (Some(archives), Some(agent)) = (archives, agent) {
        let family = AgentFamily::of(&agent.0);
        for (entity, found, id) in &entries {
            if AgentFamily::of(&found.0) == family
                && let Some(archive_state) = archives.get(&id.0)
            {
                commands.trigger(ObserveEntryArchive {
                    entity,
                    state: *archive_state,
                });
            }
        }
    }
    commands
        .entity(source)
        .remove::<EntityTarget<ArchiveRead>>();
    *state = OperationState::Succeeded;
}

fn receive_writes(mut received: ResMut<Messages<ArchiveWritten>>, mut commands: Commands) {
    for received in received.drain() {
        commands.trigger(received);
    }
}

fn written(
    receipt: On<ArchiveWritten>,
    mut operations: Query<(
        &ArchiveWrite,
        &EntityTarget<Source>,
        &mut OperationState,
        Option<&ProviderKind>,
        Option<&ProviderSessionId>,
    )>,
    sources: Query<(Option<&Origin>, Option<&AgentId>), With<Source>>,
    entries: Query<(Entity, &AgentId, &ProviderSessionId), With<Entry>>,
    mut commands: Commands,
    #[cfg(feature = "app")] contexts: Query<Option<&NativeContext>>,
    #[cfg(feature = "app")] profiles: Query<vmux_profile::ActiveProfileQuery>,
) {
    let Ok((_, parent, mut state, Some(kind), Some(id))) = operations.get_mut(receipt.operation)
    else {
        return;
    };
    if *state != OperationState::Running {
        return;
    }
    #[cfg(feature = "app")]
    if contexts
        .get(receipt.operation)
        .ok()
        .flatten()
        .is_some_and(|context| {
            let current = profiles.single().ok();
            !(*context
                == super::types::NativeContext::capture(
                    current.as_ref().map(|profile| profile.entity),
                    current.as_ref().map(|profile| &profile.profile.0),
                    current.as_ref().map(|profile| &profile.directories.0),
                ))
        })
    {
        *state = OperationState::Canceled;
        commands
            .entity(receipt.operation)
            .remove::<vmux_ecs::OperationRetained>();
        return;
    }
    let source = EntityTargetOps(*parent).entity();
    let family = AgentFamily::of(kind.0.strip_prefix("acp:").unwrap_or(&kind.0));
    let Ok((origin, Some(agent))) = sources.get(source) else {
        return;
    };
    if origin != Some(&Origin::Native) || AgentFamily::of(&agent.0) != family {
        return;
    }
    let completed_at = Instant::now();
    commands
        .entity(source)
        .insert(ArchiveWrittenAt(completed_at));
    for (entity, found, entry_id) in &entries {
        if AgentFamily::of(&found.0) != family || entry_id != id {
            continue;
        }
        commands.entity(entity).insert((
            ArchiveWrittenAt(completed_at),
            ArchiveObservedAt(i64::from(receipt.state)),
        ));
        match receipt.state {
            ArchiveState::Active(_) => {
                commands.entity(entity).remove::<ArchivedAt>();
            }
            ArchiveState::Archived(at) => {
                commands.entity(entity).insert(ArchivedAt(at));
            }
        }
    }
    *state = OperationState::Succeeded;
    commands
        .entity(receipt.operation)
        .remove::<vmux_ecs::OperationRetained>();
}
