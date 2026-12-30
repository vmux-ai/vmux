use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{EntityTargetOps, OperationRetained, OperationState, ToolOperationSet};
use vmux_job::JobSet;
use vmux_profile::ActiveProfileQuery;
use vmux_tool::state::{
    AdoptRequest, ForgetRequest, InstallRequest, OperationKey, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, OperationSucceeded, PackageRequester,
    ProviderId, Store, ToolProviderTarget, ToolStoreTarget,
};

use super::{Accepted, Configuration, ConfigurationFor, Done, Preparation, Removal, Selection};
use crate::catalog_runtime::{Catalog, Source as CatalogSource};
use crate::install_runtime as package;
use crate::removal;
use crate::store::{PackageLayout, PackageStore};

#[derive(QueryData)]
struct SelectionOp {
    entity: Entity,
    selection: &'static Selection,
    state: &'static OperationState,
    store: Option<&'static ToolStoreTarget>,
    provider: Option<&'static ToolProviderTarget>,
}

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Cancel, Phase::Advance)
                .chain()
                .before(package::InstallSet)
                .before(JobSet::Submit),
        )
        .add_systems(
            Update,
            (
                (
                    cancel::<InstallRequest>,
                    cancel::<UpdateRequest>,
                    cancel::<UninstallRequest>,
                ),
                cancel_configuration,
            )
                .chain()
                .in_set(ToolOperationSet::Cancel)
                .in_set(Phase::Cancel),
        )
        .add_systems(
            Update,
            (prepared, removed, configured)
                .chain()
                .in_set(Phase::Advance),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Cancel,
    Advance,
}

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
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    let current = profiles.single().ok();
    for (selection, request, store, provider, mut state, preparation, removal) in &mut operations {
        let valid_request = request.is_some_and(|request| {
            let key = OperationKey::from(request.0.clone());
            key.item_id.trim() == selection.id && key.provider.id() == "lsp"
        });
        let catalog_ok = selection.catalog.is_none_or(|(expected, revision)| {
            catalogs.single().is_ok_and(|(entity, catalog, source)| {
                entity == expected
                    && catalog.revision == revision
                    && catalog.ready
                    && source.profile == Some(selection.profile)
                    && source.cache
                        == PackageLayout::from(&PackageStore::from(&selection.packages))
                            .catalog_path
            })
        });
        let accepted = store
            .is_some_and(|s| EntityTargetOps(*s).entity() == selection.store_entity)
            && provider.is_some_and(|p| EntityTargetOps(*p).entity() == selection.provider)
            && stores.get(selection.store_entity).ok() == Some(&selection.store)
            && providers
                .get(selection.provider)
                .is_ok_and(|p| p.0.id() == "lsp")
            && current.as_ref().is_some_and(|p| {
                p.entity == selection.profile && p.directories.0.lsp() == selection.packages
            })
            && catalog_ok;
        if !accepted || !valid_request {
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
    configurations: Query<(Entity, &ConfigurationFor, &OperationState)>,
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

fn prepared(
    operations: Query<(SelectionOp, &Preparation)>,
    native: Query<(
        &package::Completed,
        Option<&package::Lease>,
        Has<package::Released>,
    )>,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    for (op, preparation) in &operations {
        let Ok((result, lease, released)) = native.get(preparation.0) else {
            continue;
        };
        if !released {
            if let Err(error) = &result.0 {
                commands.entity(op.entity).insert((
                    OperationFailed(error.clone()),
                    OperationFinished,
                    OperationState::Failed,
                ));
            }
            continue;
        }
        commands.entity(preparation.0).despawn();
        commands.entity(op.entity).remove::<Preparation>();
        if *op.state == OperationState::Failed {
            commands.entity(op.entity).insert(Done);
            continue;
        }
        let sel = op.selection;
        let catalog_ok = sel.catalog.is_none_or(|(expected, revision)| {
            catalogs.single().is_ok_and(|(entity, catalog, source)| {
                entity == expected
                    && catalog.revision == revision
                    && catalog.ready
                    && source.profile == Some(sel.profile)
                    && source.cache
                        == PackageLayout::from(&PackageStore::from(&sel.packages)).catalog_path
            })
        });
        let accepted = op
            .store
            .is_some_and(|s| EntityTargetOps(*s).entity() == sel.store_entity)
            && op
                .provider
                .is_some_and(|p| EntityTargetOps(*p).entity() == sel.provider)
            && stores.get(sel.store_entity).ok() == Some(&sel.store)
            && providers.get(sel.provider).is_ok_and(|p| p.0.id() == "lsp")
            && current
                .as_ref()
                .is_some_and(|p| p.entity == sel.profile && p.directories.0.lsp() == sel.packages)
            && catalog_ok;
        if *op.state != OperationState::Running || !accepted {
            commands
                .entity(op.entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(op.entity).insert((
                Done,
                OperationState::Failed,
                OperationFailed(error.clone()),
                OperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = providers.get(sel.provider) else {
            commands
                .entity(op.entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let child = commands
            .spawn((
                Name::new("Commit managed LSP package"),
                OperationRetained,
                ConfigurationFor(op.entity),
                ToolStoreTarget::new(sel.store_entity),
                ToolProviderTarget::new(sel.provider),
                OperationSpec(AdoptRequest {
                    provider: provider_id.0.clone(),
                    id: sel.id.clone(),
                    value: String::new(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(op.entity).insert(Configuration(child));
    }
}

fn removed(
    operations: Query<(SelectionOp, &Removal)>,
    native: Query<(&removal::Completed, Option<&package::Lease>), With<package::Released>>,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    for (op, removal) in &operations {
        let Ok((result, lease)) = native.get(removal.0) else {
            continue;
        };
        commands.entity(removal.0).despawn();
        commands.entity(op.entity).remove::<Removal>();
        let sel = op.selection;
        let catalog_ok = sel.catalog.is_none_or(|(expected, revision)| {
            catalogs.single().is_ok_and(|(entity, catalog, source)| {
                entity == expected
                    && catalog.revision == revision
                    && catalog.ready
                    && source.profile == Some(sel.profile)
                    && source.cache
                        == PackageLayout::from(&PackageStore::from(&sel.packages)).catalog_path
            })
        });
        let accepted = op
            .store
            .is_some_and(|s| EntityTargetOps(*s).entity() == sel.store_entity)
            && op
                .provider
                .is_some_and(|p| EntityTargetOps(*p).entity() == sel.provider)
            && stores.get(sel.store_entity).ok() == Some(&sel.store)
            && providers.get(sel.provider).is_ok_and(|p| p.0.id() == "lsp")
            && current
                .as_ref()
                .is_some_and(|p| p.entity == sel.profile && p.directories.0.lsp() == sel.packages)
            && catalog_ok;
        if *op.state != OperationState::Running || !accepted {
            commands
                .entity(op.entity)
                .insert((OperationState::Canceled, Done));
            continue;
        }
        if let Err(error) = &result.0 {
            commands.entity(op.entity).insert((
                Done,
                OperationState::Failed,
                OperationFailed(error.clone()),
                OperationFinished,
            ));
            continue;
        }
        let Ok(provider_id) = providers.get(sel.provider) else {
            commands
                .entity(op.entity)
                .insert((OperationState::Canceled, Done));
            continue;
        };
        let child = commands
            .spawn((
                Name::new("Commit LSP package removal"),
                OperationRetained,
                ConfigurationFor(op.entity),
                ToolStoreTarget::new(sel.store_entity),
                ToolProviderTarget::new(sel.provider),
                OperationSpec(ForgetRequest {
                    provider: provider_id.0.clone(),
                    id: sel.id.clone(),
                }),
            ))
            .id();
        if let Some(lease) = lease {
            commands.entity(child).insert(lease.clone());
        }
        commands.entity(op.entity).insert(Configuration(child));
    }
}

fn configured(
    operations: Query<(SelectionOp, &Configuration)>,
    configured: Query<
        (Option<&OperationSucceeded>, Option<&OperationFailed>),
        With<OperationFinished>,
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    package_changes: Query<&PackageRequester>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    for (op, configuration) in &operations {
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
            .entity(op.entity)
            .remove::<Configuration>()
            .insert(Done);
        let sel = op.selection;
        let catalog_ok = sel.catalog.is_none_or(|(expected, revision)| {
            catalogs.single().is_ok_and(|(entity, catalog, source)| {
                entity == expected
                    && catalog.revision == revision
                    && catalog.ready
                    && source.profile == Some(sel.profile)
                    && source.cache
                        == PackageLayout::from(&PackageStore::from(&sel.packages)).catalog_path
            })
        });
        let accepted = op
            .store
            .is_some_and(|s| EntityTargetOps(*s).entity() == sel.store_entity)
            && op
                .provider
                .is_some_and(|p| EntityTargetOps(*p).entity() == sel.provider)
            && stores.get(sel.store_entity).ok() == Some(&sel.store)
            && providers.get(sel.provider).is_ok_and(|p| p.0.id() == "lsp")
            && current
                .as_ref()
                .is_some_and(|p| p.entity == sel.profile && p.directories.0.lsp() == sel.packages)
            && catalog_ok;
        if *op.state != OperationState::Running || !accepted {
            commands.entity(op.entity).insert(OperationState::Canceled);
            continue;
        }
        let mut operation = commands.entity(op.entity);
        if success.is_some() {
            operation.insert((
                OperationState::Succeeded,
                OperationSucceeded(sel.message.clone()),
            ));
        } else {
            operation.insert((
                OperationState::Failed,
                OperationFailed(
                    failure
                        .map(|failure| failure.0.clone())
                        .unwrap_or_else(|| "LSP package configuration canceled".into()),
                ),
            ));
        }
        operation.insert(OperationFinished);
    }
}
