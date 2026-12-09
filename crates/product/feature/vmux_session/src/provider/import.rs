use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{CreatedAt, Cwd, Description, EntityTarget, OperationError, OperationState};

use super::ingest::Sources;
use super::{
    ConversationTitle, Destination, Entry, Generation, Import, ImportRequested, ImportSet,
    Imported, Opened, Opening, Origin, Source,
};
use crate::{
    AgentConversationTitle, AgentFamily, AgentId, CreateRequest, Created, ProviderKind,
    ProviderSessionId, ProviderSessionTombstones, Session, SessionId, SourceUpdatedAt,
};

pub(super) struct ImportPlugin;

impl BevyPlugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ImportRequested>()
            .add_message::<CreateRequest>()
            .add_message::<crate::mutation::Rejected>()
            .add_observer(finish)
            .add_observer(import)
            .add_systems(Update, reject.after(crate::mutation::CommitSet))
            .add_systems(Update, (receive, maintain).chain().in_set(ImportSet));
    }
}

#[derive(SystemParam)]
pub(crate) struct ImportLeases<'w, 's> {
    operations: Query<
        'w,
        's,
        (
            &'static Import,
            &'static ChildOf,
            &'static EntityTarget<Entry>,
            &'static Destination,
            Option<&'static Opened>,
            &'static OperationState,
            &'static ProviderKind,
            &'static ProviderSessionId,
        ),
    >,
    sources: Query<'w, 's, &'static Generation, With<Source>>,
    entries: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static AgentId,
        ),
        With<Entry>,
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    entities: Query<'w, 's, Entity>,
    tombstones: Res<'w, ProviderSessionTombstones>,
}

impl ImportLeases<'_, '_> {
    fn destination(&self, destination: Destination, opened: bool) -> bool {
        if !self.entities.contains(destination.stack) {
            return false;
        }
        if !opened
            && !self
                .parents
                .get(destination.origin)
                .is_ok_and(|parent| parent.parent() == destination.stack)
        {
            return false;
        }
        for entity in [destination.pane, destination.space, destination.window]
            .into_iter()
            .flatten()
        {
            if !self.entities.contains(entity) {
                return false;
            }
        }
        true
    }

    pub(crate) fn active(&self, operation: Entity) -> bool {
        let Ok((import, parent, target, destination, opened, state, kind, id)) =
            self.operations.get(operation)
        else {
            return false;
        };
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            return false;
        }
        let source = parent.parent();
        if !self
            .sources
            .get(source)
            .is_ok_and(|generation| generation.0 == import.generation)
        {
            return false;
        }
        let Ok((parent, entry_kind, entry_id, agent)) = self
            .entries
            .get(vmux_ecs::EntityTargetOps(*target).entity())
        else {
            return false;
        };
        if parent.parent() != source
            || kind != entry_kind
            || id != entry_id
            || crate::ProviderSessionTombstonesOps(&self.tombstones)
                .contains_family(&AgentFamily::of(&agent.0), &id.0)
        {
            return false;
        }
        self.destination(*destination, opened.is_some())
    }
}

#[derive(SystemParam)]
struct ImportCatalog<'w, 's> {
    entries: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static AgentId,
            &'static ProviderKind,
            &'static ProviderSessionId,
            Option<&'static Cwd>,
            Option<&'static Name>,
            Option<&'static Description>,
            Option<&'static CreatedAt>,
            Option<&'static SourceUpdatedAt>,
        ),
        With<Entry>,
    >,
    operations: Query<
        'w,
        's,
        (
            Entity,
            &'static ProviderSessionId,
            &'static AgentId,
            &'static OperationState,
            Option<&'static Destination>,
            Has<Opened>,
        ),
        With<Import>,
    >,
    sources: Sources<'w, 's>,
    tombstones: Res<'w, ProviderSessionTombstones>,
}

impl ImportCatalog<'_, '_> {
    fn eligible(
        &self,
        entry: Entity,
        agent: &AgentId,
    ) -> Option<(Entity, u64, AgentFamily, ProviderKind, ProviderSessionId)> {
        let (parent, found, kind, id, _, _, _, _, _) = self.entries.get(entry).ok()?;
        let source = parent.parent();
        let (generation, origin, _, _) = self.sources.details.get(source).ok()?;
        let family = AgentFamily::of(&found.0);
        if origin == Some(&Origin::Native) && !self.sources.fallback(&family)
            || AgentFamily::of(&agent.0) != family
            || crate::ProviderSessionTombstonesOps(&self.tombstones).contains_family(&family, &id.0)
        {
            return None;
        }
        Some((source, generation?.0, family, kind.clone(), id.clone()))
    }

    fn existing(
        &self,
        family: &AgentFamily,
        id: &ProviderSessionId,
    ) -> Option<(Entity, Option<Destination>, bool)> {
        for (entity, found, agent, state, destination, opened) in &self.operations {
            if found == id
                && AgentFamily::of(&agent.0) == *family
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                return Some((entity, destination.copied(), opened));
            }
        }
        None
    }

    fn create(
        &self,
        entry: Entity,
        agent: AgentId,
        operation: Entity,
    ) -> Result<Option<CreateRequest>, String> {
        let (_, _, _, id, cwd, name, description, created_at, updated_at) =
            self.entries.get(entry).map_err(|error| error.to_string())?;
        let Some(cwd) = cwd else {
            return Ok(None);
        };
        let cwd = match cwd.0.canonicalize() {
            Ok(cwd) if cwd.is_dir() => cwd,
            _ => return Err("provider working directory is unavailable".into()),
        };
        let name = match name {
            Some(name) if !name.as_str().trim().is_empty() => name.as_str().to_string(),
            _ => id.0.clone(),
        };
        Ok(Some(
            CreateRequest::imported(
                name,
                description.map_or_else(String::new, |description| description.0.clone()),
                cwd,
                agent,
                created_at.map_or(0, |at| at.0),
                updated_at.map_or(0, |at| at.0),
            )
            .leased(operation),
        ))
    }
}

fn receive(mut requests: ResMut<Messages<ImportRequested>>, mut commands: Commands) {
    for request in requests.drain() {
        commands.trigger(request);
    }
}

fn import(
    request: On<ImportRequested>,
    leases: ImportLeases,
    catalog: ImportCatalog,
    mut creates: MessageWriter<CreateRequest>,
    mut commands: Commands,
) {
    if !leases.destination(request.destination, false) {
        return;
    }
    let Some((source, generation, family, kind, id)) =
        catalog.eligible(request.entry, &request.agent)
    else {
        return;
    };
    let bundle = (
        Import { generation },
        ChildOf(source),
        EntityTarget::<Entry>::new(request.entry),
        kind,
        id,
        request.destination,
    );
    if let Some((operation, destination, opened)) = catalog.existing(&family, &bundle.4) {
        let changed = destination != Some(request.destination);
        commands.entity(operation).insert(bundle);
        if super::types::DestinationOps(request.destination).opens_in_place() {
            if changed || !opened {
                commands.entity(operation).insert(Opened);
                commands.trigger(Opening { entity: operation });
            }
        } else {
            commands.entity(operation).remove::<Opened>();
        }
        return;
    }
    let operation = commands
        .spawn((
            bundle,
            request.agent.clone(),
            vmux_ecs::Operation::bundle("provider import")
                .expect("import operation kind")
                .running(),
        ))
        .id();
    let create = match catalog.create(request.entry, request.agent.clone(), operation) {
        Ok(Some(create)) => create,
        Ok(None) => {
            commands.entity(operation).insert(OperationState::Failed);
            return;
        }
        Err(error) => {
            commands.entity(operation).insert((
                OperationState::Failed,
                OperationError::new(error).expect("bounded import error"),
            ));
            return;
        }
    };
    commands.entity(operation).insert(create.id.clone());
    if super::types::DestinationOps(request.destination).opens_in_place() {
        commands.entity(operation).insert(Opened);
        commands.trigger(Opening { entity: operation });
    }
    creates.write(create);
}

fn maintain(
    imports: Query<(Entity, &OperationState), With<Import>>,
    leases: ImportLeases,
    mut commands: Commands,
) {
    for (operation, state) in &imports {
        if matches!(state, OperationState::Pending | OperationState::Running)
            && !leases.active(operation)
        {
            commands.entity(operation).insert(OperationState::Canceled);
        }
    }
}

fn finish(
    event: On<Created>,
    imports: Query<(Entity, &SessionId, &vmux_ecs::Uuid, &EntityTarget<Entry>), With<Import>>,
    sessions: Query<(&SessionId, Option<&Children>), With<Session>>,
    records: Query<&vmux_ecs::Uuid, With<vmux_ecs::revision::Record>>,
    entries: Query<
        (
            &ProviderKind,
            &ProviderSessionId,
            Option<&ConversationTitle>,
            Option<&Name>,
        ),
        With<Entry>,
    >,
    leases: ImportLeases,
    mut commands: Commands,
) {
    let Ok((session, children)) = sessions.get(event.entity) else {
        return;
    };
    if session != &event.id {
        return;
    }
    for (operation, id, uuid, target) in &imports {
        if id != &event.id || !leases.active(operation) {
            continue;
        }
        if !children.is_some_and(|children| {
            children
                .iter()
                .any(|record| records.get(record).is_ok_and(|found| found == uuid))
        }) {
            continue;
        }
        let Ok((kind, sid, title, name)) = entries.get(vmux_ecs::EntityTargetOps(*target).entity())
        else {
            continue;
        };
        let title = match title {
            Some(title) if !title.0.trim().is_empty() => title.0.clone(),
            _ => name.map_or_else(String::new, |name| name.as_str().to_string()),
        };
        commands.entity(event.entity).insert((
            kind.clone(),
            sid.clone(),
            AgentConversationTitle(title),
        ));
        commands.entity(operation).insert(OperationState::Succeeded);
        commands.trigger(Imported {
            entity: event.entity,
            operation,
        });
        break;
    }
}

fn reject(
    mut rejected: MessageReader<crate::mutation::Rejected>,
    imports: Query<(Entity, &SessionId, &vmux_ecs::Uuid, &OperationState), With<Import>>,
    mut commands: Commands,
) {
    for rejected in rejected.read() {
        for (operation, id, uuid, state) in &imports {
            if id != &rejected.session
                || uuid.0 != rejected.operation
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            commands.entity(operation).insert(OperationState::Failed);
            if let Ok(error) = OperationError::new(format!("{:?}", rejected.reason)) {
                commands.entity(operation).insert(error);
            }
        }
    }
}
