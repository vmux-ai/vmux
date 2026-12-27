use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationRetained, OperationState, OperationTarget};

use super::{
    Accepted, Change, Manifest, Outcome, PackageCompletion, Published, Stage, Started,
    ToolPackageRequester, Waiting,
};
use crate::state::{
    ToolAdoptRequest, ToolForgetRequest, ToolInstallRequest, ToolOperationKey,
    ToolUninstallRequest, ToolUpdateRequest,
};
use crate::storage::{ReadSpec, WriteSpec};
use crate::{
    ToolInventoryChanged, ToolOperationFailed, ToolOperationFinished, ToolOperationSpec,
    ToolOperationSucceeded, ToolProviderId, ToolProviderTarget, ToolStore, ToolStoreTarget,
    ToolsManifest,
};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retire::<ToolInstallRequest>,
                retire::<ToolUpdateRequest>,
                retire::<ToolUninstallRequest>,
                retire::<ToolAdoptRequest>,
                retire::<ToolForgetRequest>,
            )
                .chain()
                .in_set(Stage::Retire),
        )
        .add_systems(
            Update,
            (
                finish::<ToolInstallRequest>,
                finish::<ToolUpdateRequest>,
                finish::<ToolUninstallRequest>,
                finish::<ToolAdoptRequest>,
                finish::<ToolForgetRequest>,
            )
                .chain()
                .in_set(Stage::Finish),
        );
    }
}

fn retire<R: Clone + Send + Sync + 'static>(
    mut operations: Query<
        (
            Entity,
            &Change,
            &ToolPackageRequester,
            &ToolStore,
            Option<&OperationTarget>,
            &mut OperationState,
        ),
        (With<Accepted<R>>, Without<Waiting>),
    >,
    requests: Query<
        (
            &Waiting,
            &OperationState,
            Option<&ToolOperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            Has<ToolOperationFinished>,
        ),
        With<Waiting>,
    >,
    stores: Query<&ToolStore>,
    providers: Query<&ToolProviderId, With<crate::observation::ManifestProvider>>,
) where
    ToolOperationKey: From<R>,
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
                        let key = ToolOperationKey::from(request.0.clone());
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
            &ToolPackageRequester,
            &ToolStore,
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
            Option<&ToolOperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
        ),
        With<Waiting>,
    >,
    stores: Query<&ToolStore>,
    providers: Query<&ToolProviderId, With<crate::observation::ManifestProvider>>,
    native: Query<&OperationTarget>,
    mut registry: Query<(
        &mut crate::tool_inventory::Registry,
        &ToolStore,
        &mut ToolsManifest,
    )>,
    mut completion: PackageCompletion,
) where
    ToolOperationKey: From<R>,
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
                        let key = ToolOperationKey::from(request.0.clone());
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
                            .write(ToolInventoryChanged(change.id.clone()));
                        requester
                            .insert((Published, ToolOperationSucceeded(change.message.clone())));
                    }
                    Err(error) => {
                        requester.insert(ToolOperationFailed(error));
                    }
                }
                requester.insert(ToolOperationFinished);
            }
        }
        completion.commands.entity(work).despawn();
        if let Some(wake) = &completion.wake {
            wake.0.wake_by_ref();
        }
    }
}
