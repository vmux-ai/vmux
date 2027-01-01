use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::component::Components;
use bevy_ecs::prelude::*;
use bevy_ecs::reflect::ReflectComponent;
use bevy_ecs::resource::IsResource;
use vmux_contract::store::{WorkspaceRestore, WorkspaceStore, WorkspaceStored};
use vmux_ecs::OperationState;
use vmux_profile::{ActiveProfileQuery, StoreDirectory};
use vmux_store::{AutoSave, Phase, Save, State};

use super::super::persistence::WriteCompleted;
use super::super::snapshot::SubmitSnapshot;
use super::{Commit, CommitFinished, CommitFlight, CommitOutcome, CommitRetired, SnapshotCaptured};

pub(super) struct CommitIoPlugin;

impl Plugin for CommitIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(capture).add_observer(receive_written);
    }
}

fn capture(
    mut captured: On<SnapshotCaptured>,
    mut commits: Query<
        (Entity, &mut Commit),
        (
            Without<CommitFlight>,
            Without<CommitOutcome>,
            Without<CommitFinished>,
        ),
    >,
    entities: Query<
        EntityRef,
        (
            Without<AutoSave<WorkspaceStore>>,
            Without<Commit>,
            Without<IsResource>,
        ),
    >,
    registry: Res<AppTypeRegistry>,
    components: &Components,
    profiles: Query<ActiveProfileQuery>,
    mut stores: Query<(&mut State, &WorkspaceRestore), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let Some(writer) = captured.writer.take() else {
        return;
    };
    let active_profile = profiles.single().ok();
    let target_entity = Entity::from(captured.target);
    let ready = stores.get_mut(target_entity).is_ok_and(|(state, restore)| {
        state.phase == Phase::Ready && state.saving == Some(captured.revision) && restore.complete
    });
    let registry = registry.read();
    let mut included = false;
    for (entity, mut commit) in &mut commits {
        if commit.store != target_entity
            || commit.request.path != writer.path
            || commit.revision > captured.revision
        {
            continue;
        }
        let requester = entities.get(commit.request.requester).is_ok_and(|entry| {
            !matches!(
                entry.get::<OperationState>(),
                Some(OperationState::Canceled | OperationState::Failed)
            )
        });
        let source = active_profile.as_ref().is_some_and(|profile| {
            profile.entity == commit.request.profile
                && PathBuf::from(StoreDirectory(&profile.directories.0)).join("store.ron")
                    == writer.path
        });
        let required_captured = entities
            .get(commit.request.required)
            .ok()
            .filter(|entry| entry.contains::<Save>())
            .and_then(|entry| {
                let mut required = Vec::new();
                for component in entry.archetype().components() {
                    let Some(id) = components.get_info(*component).and_then(|i| i.type_id()) else {
                        continue;
                    };
                    let Some(reg) = registry.get(id) else {
                        continue;
                    };
                    if reg.data::<WorkspaceStored>().is_none() {
                        continue;
                    }
                    if !writer.filter.is_allowed_by_id(id)
                        || reg.data::<ReflectComponent>().is_none()
                    {
                        return None;
                    }
                    required.push(id);
                }
                (!required.is_empty()).then_some(required)
            })
            .is_some_and(|required| {
                writer
                    .world
                    .entities
                    .iter()
                    .find(|e| e.entity == commit.request.required)
                    .is_some_and(|e| {
                        required.into_iter().all(|id| {
                            e.components.iter().any(|v| {
                                v.get_represented_type_info()
                                    .is_some_and(|i| i.type_id() == id)
                            })
                        })
                    })
            });
        if !ready || !requester || !source || !required_captured {
            commands.entity(entity).insert(CommitOutcome(Err(
                "Required workspace data was not captured".into(),
            )));
            continue;
        }
        commit.revision = captured.revision;
        commands.entity(entity).insert(CommitFlight {
            revision: captured.revision,
            capture: captured.capture.clone(),
        });
        included = true;
    }
    if captured.commit && !included {
        if let Ok((mut state, _)) = stores.get_mut(target_entity)
            && state.saving == Some(captured.revision)
        {
            state.saving = None;
            state.dirty = Some(state.dirty.unwrap_or_default().max(captured.revision));
            state.error = Some("Workspace commit has no current included requirement".into());
        }
        return;
    }
    commands.queue(SubmitSnapshot {
        capture: captured.capture.clone(),
        target: captured.target,
        revision: captured.revision,
        writer,
    });
}

fn receive_written(
    written: On<WriteCompleted>,
    commits: Query<(Entity, &Commit, &CommitFlight, Option<&CommitRetired>)>,
    mut commands: Commands,
) {
    for (entity, commit, flight, retired) in &commits {
        if commit.store != Entity::from(written.target)
            || commit.request.path != written.path
            || flight.revision != written.revision
            || flight.capture != written.capture
        {
            continue;
        }
        commands.entity(entity).remove::<CommitFlight>();
        if let Some(retired) = retired {
            commands
                .entity(entity)
                .insert(CommitOutcome(Err(retired.0.clone())));
        } else if written.result.is_ok() {
            commands.entity(entity).insert(CommitOutcome(Ok(())));
        }
    }
}
