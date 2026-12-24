use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use moonshine_save::prelude::Save;
use vmux_ecs::{
    ArchivedAt, CreatedAt, Cwd, Description, EntityTarget, OperationError, OperationState,
};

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

#[derive(SystemParam)]
pub(super) struct Sources<'w, 's> {
    pub(super) details: Query<
        'w,
        's,
        (
            Option<&'static Generation>,
            Option<&'static Origin>,
            Option<&'static AgentId>,
            Option<&'static ArchiveWrittenAt>,
        ),
        With<Source>,
    >,
    reads: Query<'w, 's, &'static EntityTarget<Read>>,
    archives: Query<'w, 's, &'static EntityTarget<ArchiveRead>>,
    native: Query<'w, 's, (&'static AgentId, &'static Origin, &'static Capability), With<Source>>,
}

impl Sources<'_, '_> {
    fn current(&self, source: Entity, operation: Entity, generation: u64) -> bool {
        self.details.get(source).is_ok_and(|(found, _, _, _)| {
            found.is_some_and(|found| found.0 == generation)
                && self
                    .reads
                    .get(source)
                    .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == operation)
        })
    }

    fn current_archive(&self, source: Entity, operation: Entity, generation: u64) -> bool {
        self.details.get(source).is_ok_and(|(found, _, _, _)| {
            found.is_some_and(|found| found.0 == generation)
                && self
                    .archives
                    .get(source)
                    .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == operation)
        })
    }

    pub(super) fn fallback(&self, family: &AgentFamily) -> bool {
        for (agent, origin, capability) in &self.native {
            if *origin == Origin::Acp
                && AgentFamily::of(&agent.0) == *family
                && *capability != Capability::Unsupported
            {
                return false;
            }
        }
        true
    }
}

#[derive(SystemParam)]
struct EntryWrites<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    keys: Query<
        'w,
        's,
        (
            Option<&'static ProviderKind>,
            Option<&'static ProviderSessionId>,
        ),
        With<Entry>,
    >,
    identities: Query<'w, 's, (Entity, &'static AgentId, &'static ProviderSessionId), With<Entry>>,
    metadata: Query<
        'w,
        's,
        (
            Option<&'static Cwd>,
            Option<&'static CreatedAt>,
            Option<&'static SourceUpdatedAt>,
            Option<&'static ArchiveObservedAt>,
        ),
        With<Entry>,
    >,
    commands: Commands<'w, 's>,
}

impl EntryWrites<'_, '_> {
    fn current(&self, source: Entity) -> HashMap<(String, String), Entity> {
        let mut current = HashMap::new();
        if let Ok(children) = self.children.get(source) {
            for child in children.iter() {
                if let Ok((Some(kind), Some(id))) = self.keys.get(child) {
                    current.insert((kind.0.clone(), id.0.clone()), child);
                }
            }
        }
        current
    }

    fn set(
        &mut self,
        existing: Option<Entity>,
        source: Entity,
        agent: &AgentId,
        entry: &ProviderSession,
        native: bool,
        archives_current: bool,
    ) {
        let entity = match existing {
            Some(entity) => entity,
            None => self.commands.spawn((Entry, ChildOf(source))).id(),
        };
        let (cwd, created_at, updated_at, _) = self
            .metadata
            .get(entity)
            .unwrap_or((None, None, None, None));
        let cwd = if native && entry.cwd.is_empty() {
            cwd.cloned().unwrap_or_default()
        } else {
            Cwd(PathBuf::from(&entry.cwd))
        };
        let created_at = if native && entry.created_at == 0 {
            created_at.copied().unwrap_or_default()
        } else {
            CreatedAt(entry.created_at)
        };
        let updated_at = if native {
            updated_at.map_or(entry.updated_at, |old| old.0.max(entry.updated_at))
        } else {
            entry.updated_at
        };
        self.commands.entity(entity).insert((
            ProviderKind(entry.kind.clone()),
            ProviderSessionId(entry.sid.clone()),
            agent.clone(),
            Name::new(entry.name.clone()),
            Description(entry.description.clone()),
            cwd,
            created_at,
            SourceUpdatedAt(updated_at),
            ConversationTitle(entry.conversation_title.clone()),
            LastPrompt(entry.last_prompt.clone()),
        ));
        if archives_current && let Some(archive) = entry.archive {
            self.observe(entity, archive);
        }
        self.commands.entity(entity).remove::<Save>();
    }

    fn observe(&mut self, entity: Entity, state: ArchiveState) {
        if self
            .metadata
            .get(entity)
            .is_ok_and(|(_, _, _, old)| old.is_some_and(|old| old.0 > state.updated_at()))
        {
            return;
        }
        self.commands
            .entity(entity)
            .insert(ArchiveObservedAt(state.updated_at()));
        match state {
            ArchiveState::Active(_) => {
                self.commands.entity(entity).remove::<ArchivedAt>();
            }
            ArchiveState::Archived(at) => {
                self.commands.entity(entity).insert(ArchivedAt(at));
            }
        }
    }

    fn matching(&self, family: &AgentFamily, id: Option<&ProviderSessionId>) -> Vec<Entity> {
        let mut targets = Vec::new();
        for (entity, agent, found) in &self.identities {
            if AgentFamily::of(&agent.0) == *family && id.is_none_or(|id| found == id) {
                targets.push(entity);
            }
        }
        targets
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
    sources: Sources,
    mut entries: EntryWrites,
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
    if !sources.current(source, receipt.operation, read.generation) {
        *state = OperationState::Canceled;
        if sources.details.contains(source)
            && sources.reads.get(source).is_ok_and(|target| {
                vmux_ecs::EntityTargetOps(*target).entity() == receipt.operation
            })
        {
            commands
                .entity(source)
                .insert(Capability::Failed)
                .remove::<EntityTarget<Read>>();
        }
        return;
    }
    let incoming = match std::mem::replace(&mut receipt.result, Ok(Vec::new())) {
        Ok(entries) => entries,
        Err(error) => {
            if let Ok(error) = OperationError::new(error) {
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
    let (_, origin, agent, written) = sources.details.get(source).expect("current source");
    let Some(agent) = agent else {
        return;
    };
    let native = origin == Some(&Origin::Native);
    let archives_current = match (started, written) {
        (Some(read), Some(written)) => read.0 >= written.0,
        _ => true,
    };
    let mut current = entries.current(source);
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
        entries.set(
            current.remove(&key),
            source,
            agent,
            &incoming[position],
            native,
            archives_current,
        );
    }
    for (_, entity) in current {
        entries.commands.entity(entity).despawn();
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
    sources: Sources,
    mut entries: EntryWrites,
    mut commands: Commands,
    #[cfg(feature = "app")] contexts: Query<Option<&NativeContext>>,
    #[cfg(feature = "app")] profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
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
    let source = vmux_ecs::EntityTargetOps(*parent).entity();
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
        if sources
            .archives
            .get(source)
            .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == receipt.operation)
        {
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
        }
        return;
    }
    if !sources.current_archive(source, receipt.operation, read.generation) {
        *state = OperationState::Canceled;
        if sources
            .archives
            .get(source)
            .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == receipt.operation)
        {
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
        }
        return;
    }
    let archives = match std::mem::replace(&mut receipt.result, Ok(None)) {
        Ok(archives) => archives,
        Err(error) => {
            if let Ok(error) = OperationError::new(error) {
                commands.entity(receipt.operation).insert(error);
            }
            *state = OperationState::Failed;
            commands
                .entity(source)
                .remove::<EntityTarget<ArchiveRead>>();
            return;
        }
    };
    let (_, _, agent, written) = sources.details.get(source).expect("current archive source");
    let current = match (started, written) {
        (Some(read), Some(written)) => read.0 >= written.0,
        _ => true,
    };
    if current && let (Some(archives), Some(agent)) = (archives, agent) {
        let family = AgentFamily::of(&agent.0);
        let mut observations = Vec::new();
        for (entity, found, id) in &entries.identities {
            if AgentFamily::of(&found.0) == family
                && let Some(state) = archives.get(&id.0)
            {
                observations.push((entity, *state));
            }
        }
        for (entity, state) in observations {
            entries.observe(entity, state);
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
    sources: Sources,
    mut entries: EntryWrites,
    mut commands: Commands,
    #[cfg(feature = "app")] contexts: Query<Option<&NativeContext>>,
    #[cfg(feature = "app")] profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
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
    let source = vmux_ecs::EntityTargetOps(*parent).entity();
    let family = AgentFamily::of(kind.0.strip_prefix("acp:").unwrap_or(&kind.0));
    let Ok((_, origin, Some(agent), _)) = sources.details.get(source) else {
        return;
    };
    if origin != Some(&Origin::Native) || AgentFamily::of(&agent.0) != family {
        return;
    }
    let completed_at = Instant::now();
    commands
        .entity(source)
        .insert(ArchiveWrittenAt(completed_at));
    for entity in entries.matching(&family, Some(id)) {
        entries.commands.entity(entity).insert((
            ArchiveWrittenAt(completed_at),
            ArchiveObservedAt(receipt.state.updated_at()),
        ));
        match receipt.state {
            ArchiveState::Active(_) => {
                entries.commands.entity(entity).remove::<ArchivedAt>();
            }
            ArchiveState::Archived(at) => {
                entries.commands.entity(entity).insert(ArchivedAt(at));
            }
        }
    }
    *state = OperationState::Succeeded;
    commands
        .entity(receipt.operation)
        .remove::<vmux_ecs::OperationRetained>();
}
