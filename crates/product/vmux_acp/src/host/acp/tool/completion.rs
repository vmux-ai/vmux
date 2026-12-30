use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationRetained, OperationState};
use vmux_profile::ActiveProfileQuery;
use vmux_tool::state::{
    AdoptRequest, ForgetRequest, InstallRequest, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, OperationSucceeded, ProviderId, Store,
    ToolProviderTarget, ToolStoreTarget,
};

use super::{
    Accepted, Configuration, ConfigurationFor, Done, Preparation, REGISTRY_CACHE_FILE, Removal,
    Selection, ToolPhase,
};
use crate::host::acp::package;
use crate::host::acp::registry::{Catalog, CatalogSource};

pub(super) struct CompletionPlugin;

impl Plugin for CompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (validate_selections, prepared, removed, configured)
                .chain()
                .in_set(ToolPhase::Complete),
        )
        .add_systems(
            PostUpdate,
            (
                release::<InstallRequest>,
                release::<UpdateRequest>,
                release::<UninstallRequest>,
                orphaned,
            )
                .after(vmux_job::JobSet::Cleanup),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct SelectionInvalid;

fn validate_selections(
    operations: Query<
        (
            Entity,
            &Selection,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            &OperationState,
            Has<SelectionInvalid>,
        ),
        Or<(With<Preparation>, With<Removal>, With<Configuration>)>,
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    let active_catalog = catalogs.single().ok();
    let active_policy = policy.single().ok();
    for (entity, selection, store, provider, state, invalid) in &operations {
        if *state != OperationState::Running {
            continue;
        }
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
        if (!base_valid || !catalog_valid) && !invalid {
            commands.entity(entity).insert(SelectionInvalid);
        }
    }
}

fn prepared(
    operations: Populated<(
        Entity,
        &Selection,
        &Preparation,
        &OperationState,
        Has<SelectionInvalid>,
    )>,
    native: Query<(&package::Prepared, Option<&package::Lease>), With<package::Released>>,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, selection, preparation, state, invalid) in &operations {
        let Ok((result, lease)) = native.get(preparation.0) else {
            continue;
        };
        commands.entity(preparation.0).despawn();
        commands.entity(entity).remove::<Preparation>();
        if *state != OperationState::Running || invalid {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(entity).insert((
                Done,
                OperationState::Failed,
                OperationFailed(error.clone()),
                OperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = providers.get(selection.provider) else {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let provider = provider_id.0.clone();
        let child = commands
            .spawn((
                Name::new("Commit managed ACP package"),
                OperationRetained,
                ConfigurationFor(entity),
                ToolStoreTarget::new(selection.store_entity),
                ToolProviderTarget::new(selection.provider),
                OperationSpec(AdoptRequest {
                    provider,
                    id: selection.id.clone(),
                    value: String::new(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(entity).insert(Configuration(child));
    }
}

fn removed(
    operations: Populated<(
        Entity,
        &Selection,
        &Removal,
        &OperationState,
        Has<SelectionInvalid>,
    )>,
    native: Query<(&package::Removed, Option<&package::Lease>), With<package::Released>>,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, selection, removal, state, invalid) in &operations {
        let Ok((result, lease)) = native.get(removal.0) else {
            continue;
        };
        commands.entity(removal.0).despawn();
        commands.entity(entity).remove::<Removal>();
        if *state != OperationState::Running || invalid {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(entity).insert((
                Done,
                OperationState::Failed,
                OperationFailed(error.clone()),
                OperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = providers.get(selection.provider) else {
            commands
                .entity(entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let provider = provider_id.0.clone();
        let child = commands
            .spawn((
                Name::new("Commit ACP package removal"),
                OperationRetained,
                ConfigurationFor(entity),
                ToolStoreTarget::new(selection.store_entity),
                ToolProviderTarget::new(selection.provider),
                OperationSpec(ForgetRequest {
                    provider,
                    id: selection.id.clone(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(entity).insert(Configuration(child));
    }
}

fn configured(
    operations: Populated<(
        Entity,
        &Selection,
        &Configuration,
        &OperationState,
        Has<SelectionInvalid>,
    )>,
    configured: Query<
        (Option<&OperationSucceeded>, Option<&OperationFailed>),
        With<OperationFinished>,
    >,
    package_changes: Query<&vmux_tool::PackageRequester>,
    mut commands: Commands,
) {
    for (entity, selection, configuration, state, invalid) in &operations {
        if package_changes
            .iter()
            .any(|requester| requester.0 == configuration.0)
        {
            continue;
        }
        let Ok((success, failure)) = configured.get(configuration.0) else {
            continue;
        };
        commands.entity(configuration.0).despawn();
        commands
            .entity(entity)
            .remove::<Configuration>()
            .insert(Done);
        if *state != OperationState::Running || invalid {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        let mut operation = commands.entity(entity);
        if success.is_some() {
            operation.insert((
                OperationState::Succeeded,
                OperationSucceeded(selection.message.clone()),
            ));
        } else {
            operation.insert((
                OperationState::Failed,
                OperationFailed(
                    failure
                        .map(|failure| failure.0.clone())
                        .unwrap_or_else(|| "ACP package configuration canceled".into()),
                ),
            ));
        }
        operation.insert(OperationFinished);
    }
}

fn release<R: Send + Sync + 'static>(
    operations: Query<
        (Entity, &Selection, &OperationState),
        (
            With<Done>,
            With<Accepted<R>>,
            Without<Preparation>,
            Without<Removal>,
            Without<Configuration>,
        ),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, selection, state) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut operation = commands.entity(entity);
        operation.remove::<(Selection, SelectionInvalid, Done, Accepted<R>)>();
        if selection.release {
            operation.remove::<OperationRetained>();
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn orphaned(
    configurations: Populated<(Entity, &ConfigurationFor), With<OperationFinished>>,
    owners: Query<(), With<Selection>>,
    package_changes: Query<&vmux_tool::PackageRequester>,
    mut commands: Commands,
) {
    for (entity, owner) in &configurations {
        if !owners.contains(owner.0)
            && !package_changes
                .iter()
                .any(|requester| requester.0 == entity)
        {
            commands.entity(entity).despawn();
        }
    }
}
