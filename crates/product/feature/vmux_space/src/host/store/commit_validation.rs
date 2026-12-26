use std::any::TypeId;

use bevy_ecs::component::Components;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_ecs::resource::IsResource;
use bevy_ecs::system::SystemParam;
use bevy_world_serialization::WorldFilter;
use moonshine_save::prelude::Save;
use vmux_contract::store::{
    WorkspaceCommitRequest, WorkspaceRestore, WorkspaceStore, WorkspaceStored,
};
use vmux_ecs::profile::{ActiveProfile, ActiveProfileQuery};
use vmux_ecs::store::{AutoSave, Phase, State, StorePath};
use vmux_ecs::{EntityTarget, OperationState};

use super::commit::Commit;
use super::persistence::SaveAdmission;
use super::schema::SnapshotFilter;
use super::snapshot::SnapshotWriter;

#[derive(SystemParam)]
pub(super) struct CommitSchema<'w, 's> {
    entities: Query<
        'w,
        's,
        EntityRef<'static>,
        (
            With<Save>,
            Without<AutoSave<WorkspaceStore>>,
            Without<Commit>,
            Without<IsResource>,
        ),
    >,
    registry: Res<'w, AppTypeRegistry>,
    components: &'w Components,
}

#[derive(SystemParam)]
pub(super) struct CommitAdmission<'w, 's> {
    pub(super) state: ParamSet<
        'w,
        's,
        (
            SaveAdmission<'w, 's>,
            Query<
                'w,
                's,
                (
                    Entity,
                    &'static StorePath,
                    &'static EntityTarget<ActiveProfile>,
                    &'static mut State,
                    &'static SnapshotFilter,
                    &'static WorkspaceRestore,
                ),
                With<AutoSave<WorkspaceStore>>,
            >,
        ),
    >,
    profiles: Query<'w, 's, ActiveProfileQuery>,
    requesters: Query<'w, 's, Option<&'static OperationState>>,
}

impl CommitAdmission<'_, '_> {
    pub(super) fn requester_active(&self, requester: Entity) -> Result<(), String> {
        match self.requesters.get(requester) {
            Err(_) => Err("Workspace commit requester is absent".to_string()),
            Ok(Some(OperationState::Canceled | OperationState::Failed)) => {
                Err("Workspace commit requester is canceled".to_string())
            }
            Ok(_) => Ok(()),
        }
    }

    pub(super) fn source(&mut self, request: &WorkspaceCommitRequest) -> Result<Entity, String> {
        let current = self.profiles.single().ok();
        if !current.is_some_and(|profile| {
            profile.entity == request.profile
                && profile.directories.0.store().join("store.ron") == request.path
        }) {
            return Err("Workspace commit profile is not current".into());
        }
        if !self.state.p0().accepts(&request.path) {
            return Err("Workspace save admission refused the commit".into());
        }
        let mut matching = None;
        for (entity, path, owner, state, _, restore) in &self.state.p1() {
            if path.0 != request.path
                || vmux_ecs::EntityTargetOps(*owner).entity() != request.profile
            {
                continue;
            }
            if matching.is_some() {
                return Err("Workspace commit source is ambiguous".into());
            }
            if state.phase != Phase::Ready || !restore.complete {
                return Err("Workspace restore is not ready".into());
            }
            matching = Some(entity);
        }
        matching.ok_or_else(|| "Workspace commit source does not match the profile and path".into())
    }
}

impl CommitSchema<'_, '_> {
    pub(super) fn required(
        &self,
        entity: Entity,
        filter: &WorldFilter,
    ) -> Result<Vec<TypeId>, String> {
        let entity = self
            .entities
            .get(entity)
            .map_err(|_| "Required entity is absent")?;
        if !entity.contains::<Save>() {
            return Err("Required entity is not stored".into());
        }
        let registry = self.registry.read();
        let mut required = Vec::new();
        for component in entity.archetype().components() {
            let Some(id) = self
                .components
                .get_info(*component)
                .and_then(|info| info.type_id())
            else {
                continue;
            };
            let Some(registration) = registry.get(id) else {
                continue;
            };
            if registration.data::<WorkspaceStored>().is_none() {
                continue;
            }
            if !filter.is_allowed_by_id(id) || registration.data::<ReflectComponent>().is_none() {
                return Err(
                    "Required registered component is omitted by the workspace schema".into(),
                );
            }
            required.push(id);
        }
        if required.is_empty() {
            return Err("Required entity has no registered workspace data".into());
        }
        Ok(required)
    }

    pub(super) fn captured(&self, entity: Entity, writer: &SnapshotWriter) -> bool {
        let Ok(required) = self.required(entity, &writer.filter) else {
            return false;
        };
        let Some(captured) = writer
            .saved
            .world
            .entities
            .iter()
            .find(|entry| entry.entity == entity)
        else {
            return false;
        };
        for id in required {
            if !captured.components.iter().any(|value| {
                value
                    .get_represented_type_info()
                    .is_some_and(|info| info.type_id() == id)
            }) {
                return false;
            }
        }
        true
    }
}
