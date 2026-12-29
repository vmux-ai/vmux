use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationRetained, OperationState, OperationTarget};

use super::{
    Accepted, Change, Manifest, Outcome, PackageCompletion, PackageRequester, Published, Stage,
    Started, Waiting,
};
use crate::state::{
    AdoptRequest, ForgetRequest, InstallRequest, OperationKey, UninstallRequest, UpdateRequest,
};
use crate::storage::{ReadSpec, WriteSpec};
use crate::{
    InventoryChanged, OperationFailed, OperationFinished, OperationSpec, OperationSucceeded,
    ProviderId, Store, ToolProviderTarget, ToolStoreTarget, ToolsManifest,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RetirePhase {
    Mutate,
    Track,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinishPhase {
    Mutate,
    Track,
}

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (RetirePhase::Mutate, RetirePhase::Track)
                .chain()
                .in_set(Stage::Retire),
        )
        .configure_sets(
            Update,
            (FinishPhase::Mutate, FinishPhase::Track)
                .chain()
                .in_set(Stage::Finish),
        )
        .add_systems(
            Update,
            (
                retire::<InstallRequest>,
                retire::<UpdateRequest>,
                retire::<UninstallRequest>,
            )
                .chain()
                .in_set(RetirePhase::Mutate),
        )
        .add_systems(
            Update,
            (retire::<AdoptRequest>, retire::<ForgetRequest>)
                .chain()
                .in_set(RetirePhase::Track),
        )
        .add_systems(
            Update,
            (
                finish::<InstallRequest>,
                finish::<UpdateRequest>,
                finish::<UninstallRequest>,
            )
                .chain()
                .in_set(FinishPhase::Mutate),
        )
        .add_systems(
            Update,
            (finish::<AdoptRequest>, finish::<ForgetRequest>)
                .chain()
                .in_set(FinishPhase::Track),
        );
    }
}

fn retire<R: Clone + Send + Sync + 'static>(
    mut operations: Query<
        (
            Entity,
            &Change,
            &PackageRequester,
            &Store,
            Option<&OperationTarget>,
            &mut OperationState,
        ),
        (With<Accepted<R>>, Without<Waiting>),
    >,
    requests: Query<
        (
            &Waiting,
            &OperationState,
            Option<&OperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            Has<OperationFinished>,
        ),
        With<Waiting>,
    >,
    stores: Query<&Store>,
    providers: Query<&ProviderId, With<crate::observation::ManifestProvider>>,
) where
    OperationKey: From<R>,
{
    for (work, change, requester, captured, target, mut state) in &mut operations {
        if !matches!(*state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let valid = match requests.get(requester.0) {
            Ok((waiting, state, request, store, provider, finished)) => {
                waiting.work == work
                    && !finished
                    && matches!(state, OperationState::Pending | OperationState::Running)
                    && target.is_some_and(|target| target.entity() == change.store)
                    && store.is_some_and(|s| vmux_ecs::EntityTargetOps(*s).entity() == change.store)
                    && provider
                        .is_some_and(|p| vmux_ecs::EntityTargetOps(*p).entity() == change.provider)
                    && stores.get(change.store).ok() == Some(captured)
                    && providers
                        .get(change.provider)
                        .is_ok_and(|p| p.0 == change.id)
                    && request.is_some_and(|request| {
                        let key = OperationKey::from(request.0.clone());
                        key.item_id.trim() == change.item && key.provider == change.id
                    })
            }
            Err(_) => false,
        };
        if !valid {
            *state = OperationState::Canceled;
        }
    }
}

fn finish<R: Clone + Send + Sync + 'static>(
    operations: Query<
        (
            Entity,
            &Change,
            &PackageRequester,
            &Store,
            &OperationState,
            Option<&Manifest>,
            Option<&Outcome>,
            Has<ReadSpec>,
            Has<WriteSpec>,
            Has<Started>,
        ),
        With<Accepted<R>>,
    >,
    requests: Query<
        (
            &Waiting,
            &OperationState,
            Option<&OperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
        ),
        With<Waiting>,
    >,
    stores: Query<&Store>,
    providers: Query<&ProviderId, With<crate::observation::ManifestProvider>>,
    native: Query<&OperationTarget>,
    mut registry: Query<(
        &mut crate::tool_inventory::Registry,
        &Store,
        &mut ToolsManifest,
    )>,
    mut completion: PackageCompletion,
) where
    OperationKey: From<R>,
{
    for (
        work,
        change,
        package_requester,
        store,
        state,
        manifest,
        outcome,
        reading,
        writing,
        started,
    ) in &operations
    {
        if reading || writing || native.iter().any(|target| target.entity() == work) {
            continue;
        }
        if matches!(state, OperationState::Pending | OperationState::Running) && outcome.is_none() {
            continue;
        }
        let requester = requests
            .get(package_requester.0)
            .ok()
            .filter(|(waiting, _, _, _, _)| waiting.work == work);
        let valid = *state == OperationState::Running
            && requester.is_some_and(|(_, state, request, target, provider)| {
                *state == OperationState::Running
                    && target
                        .is_some_and(|s| vmux_ecs::EntityTargetOps(*s).entity() == change.store)
                    && provider
                        .is_some_and(|p| vmux_ecs::EntityTargetOps(*p).entity() == change.provider)
                    && stores.get(change.store).ok() == Some(store)
                    && providers
                        .get(change.provider)
                        .is_ok_and(|p| p.0 == change.id)
                    && request.is_some_and(|request| {
                        let key = OperationKey::from(request.0.clone());
                        key.item_id.trim() == change.item && key.provider == change.id
                    })
            });
        let success = valid && outcome.is_some_and(|outcome| outcome.0.is_ok());
        if started {
            for (mut registry, current, mut committed) in &mut registry {
                if current != store {
                    continue;
                }
                if success && let Some(manifest) = manifest {
                    committed.clone_from(&manifest.0);
                }
                registry.dirty = true;
                registry.generation = registry.generation.wrapping_add(1);
            }
        }
        if let Some((_, state, _, _, _)) = requester {
            let mut requester = completion.commands.entity(package_requester.0);
            requester.remove::<Waiting>();
            if change.release_requester {
                requester.remove::<OperationRetained>();
            }
            if matches!(state, OperationState::Pending | OperationState::Running) {
                let result = match (valid, outcome) {
                    (true, Some(outcome)) => outcome.0.clone(),
                    _ => Err("package operation owner changed".into()),
                };
                match result {
                    Ok(()) => {
                        completion
                            .changed
                            .write(InventoryChanged(change.id.clone()));
                        requester.insert((Published, OperationSucceeded(change.message.clone())));
                    }
                    Err(error) => {
                        requester.insert(OperationFailed(error));
                    }
                }
                requester.insert(OperationFinished);
            }
        }
        completion.commands.entity(work).despawn();
        if let Some(wake) = &completion.wake {
            wake.0.wake_by_ref();
        }
    }
}
