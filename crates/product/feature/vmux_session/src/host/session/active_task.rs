use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::ActiveTask;
use vmux_ecs::page::ActiveTaskProjection;
use vmux_ecs::{Description, EntityTarget};
use vmux_session::{RunState, RunStateOps, Session, Stage, StageDefinition, StageId};

#[derive(SystemParam)]
pub(super) struct ActiveTaskChanges<'w, 's> {
    session_entities: Query<'w, 's, (), With<Session>>,
    stage_entities: Query<'w, 's, (), With<StageDefinition>>,
    changed_targets: Query<'w, 's, (), Changed<EntityTarget<Session>>>,
    changed_sessions: Query<
        'w,
        's,
        (),
        (
            With<Session>,
            Or<(
                Changed<Name>,
                Changed<Description>,
                Changed<Stage>,
                Changed<RunState>,
            )>,
        ),
    >,
    changed_stages:
        Query<'w, 's, (), (With<StageDefinition>, Or<(Changed<StageId>, Changed<Name>)>)>,
    removed_targets: RemovedComponents<'w, 's, EntityTarget<Session>>,
    removed_sessions: RemovedComponents<'w, 's, Session>,
    removed_names: RemovedComponents<'w, 's, Name>,
    removed_descriptions: RemovedComponents<'w, 's, Description>,
    removed_stages: RemovedComponents<'w, 's, Stage>,
    removed_states: RemovedComponents<'w, 's, RunState>,
    removed_stage_definitions: RemovedComponents<'w, 's, StageDefinition>,
    removed_stage_ids: RemovedComponents<'w, 's, StageId>,
}

impl ActiveTaskChanges<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let mut changed = !self.changed_targets.is_empty()
            || !self.changed_sessions.is_empty()
            || !self.changed_stages.is_empty();
        changed |= Self::drain_removed(&mut self.removed_targets);
        changed |= Self::drain_removed(&mut self.removed_sessions);
        changed |= Self::drain_removed(&mut self.removed_stage_definitions);
        for entity in self.removed_names.read() {
            changed |=
                self.session_entities.contains(entity) || self.stage_entities.contains(entity);
        }
        for entity in self.removed_descriptions.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_stages.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_states.read() {
            changed |= self.session_entities.contains(entity);
        }
        for entity in self.removed_stage_ids.read() {
            changed |= self.stage_entities.contains(entity);
        }
        changed
    }

    fn drain_removed<T: Component>(removed: &mut RemovedComponents<T>) -> bool {
        let changed = !removed.is_empty();
        removed.clear();
        changed
    }
}

pub(super) fn project(
    mut changes: ActiveTaskChanges,
    stacks: Query<(
        Entity,
        &EntityTarget<Session>,
        Option<&ActiveTaskProjection>,
    )>,
    stale: Query<Entity, (With<ActiveTaskProjection>, Without<EntityTarget<Session>>)>,
    sessions: Query<(&Name, &Description, &Stage, Option<&RunState>), With<Session>>,
    stages: Query<(&StageId, &Name), With<StageDefinition>>,
    mut commands: Commands,
) {
    if !changes.is_changed() && stale.is_empty() {
        return;
    }
    for entity in &stale {
        commands.entity(entity).remove::<ActiveTaskProjection>();
    }
    for (stack, target, current) in &stacks {
        let session = vmux_ecs::EntityTargetOps(*target).entity();
        let Ok((name, description, stage, runtime)) = sessions.get(session) else {
            if current.is_some() {
                commands.entity(stack).remove::<ActiveTaskProjection>();
            }
            continue;
        };
        let stage_name = stages
            .iter()
            .find_map(|(id, stage_name)| (id == &stage.0).then(|| stage_name.as_str().to_string()))
            .unwrap_or_else(|| stage.0.0.clone());
        let next = ActiveTaskProjection(ActiveTask {
            name: name.as_str().to_string(),
            description: description.0.clone(),
            stage: stage.0.0.clone(),
            stage_name,
            runtime: runtime
                .map(|state| RunStateOps(state).status())
                .unwrap_or("inactive")
                .to_string(),
        });
        if current != Some(&next) {
            commands.entity(stack).insert(next);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, PostUpdate};

    use super::*;

    #[test]
    fn projects_task_stage_and_runtime_onto_targeted_stack_and_clears_on_removal() {
        let mut app = App::new();
        app.add_systems(PostUpdate, project);
        let session = app
            .world_mut()
            .spawn((
                Session,
                Name::new("Ship session manager"),
                Description("End-to-end slice".into()),
                Stage(StageId("in_review".into())),
                RunState::Streaming,
            ))
            .id();
        let stage = app
            .world_mut()
            .spawn((
                StageDefinition,
                StageId("in_review".into()),
                Name::new("session-stage-in-review"),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();

        app.update();
        let projected = &app.world().get::<ActiveTaskProjection>(stack).unwrap().0;
        assert_eq!(projected.name, "Ship session manager");
        assert_eq!(projected.description, "End-to-end slice");
        assert_eq!(projected.stage, "in_review");
        assert_eq!(projected.stage_name, "session-stage-in-review");
        assert_eq!(projected.runtime, "streaming");

        app.world_mut().entity_mut(session).remove::<RunState>();
        app.world_mut().despawn(stage);
        app.update();
        let updated = &app.world().get::<ActiveTaskProjection>(stack).unwrap().0;
        assert_eq!(updated.runtime, "inactive");
        assert_eq!(updated.stage_name, "in_review");

        app.world_mut()
            .entity_mut(stack)
            .remove::<EntityTarget<Session>>();
        app.update();
        assert!(app.world().get::<ActiveTaskProjection>(stack).is_none());
    }
}
