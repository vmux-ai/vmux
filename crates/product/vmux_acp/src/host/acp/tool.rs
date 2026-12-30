use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_os::installer::activation::ActivationSet;
use vmux_profile::ActiveProfileQuery;
use vmux_tool::state::{InstallRequest, OperationKey, UninstallRequest, UpdateRequest};
use vmux_tool::{
    OperationFinished, OperationSpec, ProviderId, Store, ToolProviderTarget, ToolStoreTarget,
};

#[cfg(test)]
use super::registry::RegistryAgent;
use super::registry::{Catalog, CatalogSource};

mod completion;
mod route;

pub(super) struct AcpToolPlugin;

impl Plugin for AcpToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((route::RoutePlugin, completion::CompletionPlugin))
            .configure_sets(
                Update,
                (ToolPhase::Cancel, ToolPhase::Complete)
                    .chain()
                    .before(ActivationSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(
                Update,
                (
                    (
                        cancel::<InstallRequest>,
                        cancel::<UpdateRequest>,
                        cancel::<UninstallRequest>,
                    )
                        .in_set(vmux_ecs::ToolOperationSet::Cancel),
                    cancel_configuration.in_set(vmux_ecs::ToolOperationSet::Cancel),
                )
                    .chain()
                    .in_set(ToolPhase::Cancel),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ToolPhase {
    Cancel,
    Complete,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Accepted<R: Send + Sync + 'static>(PhantomData<R>);

#[derive(Component)]
struct Selection {
    store_entity: Entity,
    store: Store,
    provider: Entity,
    profile: Entity,
    agents: PathBuf,
    catalog: Option<(Entity, u64)>,
    id: String,
    message: String,
    release: bool,
}

#[derive(Component)]
struct Preparation(Entity);

#[derive(Component)]
struct Removal(Entity);

#[derive(Component)]
struct Configuration(Entity);

#[derive(Component)]
struct ConfigurationFor(Entity);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Done;

const REGISTRY_CACHE_FILE: &str = "registry.json";

fn cancel<R: Clone + Send + Sync + 'static>(
    mut operations: Query<
        (
            &Selection,
            Option<&OperationSpec<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            &mut OperationState,
            Option<&Preparation>,
            Option<&Removal>,
        ),
        With<Accepted<R>>,
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    let current = profiles.single().ok();
    let active_catalog = catalogs.single().ok();
    let active_policy = policy.single().ok();
    for (selection, request, store, provider, mut state, preparation, removal) in &mut operations {
        let valid_request = request.is_some_and(|request| {
            let key = OperationKey::from(request.0.clone());
            key.item_id.trim() == selection.id && key.provider.id() == "acp"
        });
        let base_valid = store.is_some_and(|store| {
            vmux_ecs::EntityTargetOps(*store).entity() == selection.store_entity
        }) && provider.is_some_and(|provider| {
            vmux_ecs::EntityTargetOps(*provider).entity() == selection.provider
        }) && stores.get(selection.store_entity).ok() == Some(&selection.store)
            && providers
                .get(selection.provider)
                .is_ok_and(|provider| provider.0.id() == "acp")
            && current.as_ref().map(|profile| profile.entity) == Some(selection.profile)
            && current
                .as_ref()
                .is_some_and(|profile| profile.directories.0.agents() == selection.agents);
        let catalog_valid = selection.catalog.is_none_or(|(expected, revision)| {
            active_catalog
                .zip(active_policy)
                .is_some_and(|((entity, catalog, source), policy)| {
                    entity == expected
                        && catalog.revision == revision
                        && catalog.ready
                        && source.profile == Some(selection.profile)
                        && source.cache == selection.agents.join(REGISTRY_CACHE_FILE)
                        && source.url == policy.url
                })
        });
        if !base_valid || !catalog_valid || !valid_request {
            *state = OperationState::Canceled;
        }
        if *state == OperationState::Canceled
            && let Some(native) = preparation
                .map(|preparation| preparation.0)
                .or_else(|| removal.map(|removal| removal.0))
            && let Ok(mut native) = commands.get_entity(native)
        {
            native.try_insert(OperationState::Canceled);
        }
    }
}

fn cancel_configuration(
    configurations: Populated<(Entity, &ConfigurationFor, &OperationState)>,
    owners: Query<(&Configuration, &OperationState, Has<OperationFinished>), With<Selection>>,
    mut commands: Commands,
) {
    for (entity, owner, state) in &configurations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let current = owners
            .get(owner.0)
            .is_ok_and(|(configuration, state, finished)| {
                configuration.0 == entity
                    && !finished
                    && matches!(state, OperationState::Pending | OperationState::Running)
            });
        if !current {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

#[cfg(test)]
mod tests;
