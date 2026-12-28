use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{
    OperationBundle, OperationRetained, OperationState, OperationTarget, ToolOperationSet,
};
use vmux_os::installer::package_path::PackageName;
use vmux_os::installer::store::PackageStore;
use vmux_profile::ActiveProfileQuery;
use vmux_tool::state::{
    InstallRequest, OperationKey, OperationKind, UninstallRequest, UpdateRequest,
};
use vmux_tool::{
    OperationFailed, OperationFinished, OperationSpec, ProviderId, Store, StoreOperation,
    ToolProviderTarget, ToolStoreTarget,
};

use super::{Accepted, Preparation, REGISTRY_CACHE_FILE, Removal, Selection};
use crate::host::acp::package;
use crate::host::acp::registry::{Catalog, CatalogSource, RegistryAgent};

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                install::<InstallRequest>,
                install::<UpdateRequest>,
                uninstall,
            )
                .in_set(ToolOperationSet::Route),
        );
    }
}

fn install<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (
            Entity,
            &OperationSpec<R>,
            &ToolStoreTarget,
            &ToolProviderTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (Without<Selection>, Without<OperationFinished>),
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    agents: Query<(&RegistryAgent, &ChildOf)>,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    let active_catalog = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policy.single().ok())
        .and_then(|((current, (entity, catalog, source)), policy)| {
            let profile = current.entity;
            let agents_dir = current.directories.0.agents();
            (!catalog.loading
                && catalog.ready
                && source.profile == Some(profile)
                && source.cache == agents_dir.join(REGISTRY_CACHE_FILE)
                && source.url == policy.url)
                .then_some((profile, agents_dir, entity, catalog.revision))
        });
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || !providers
                .get(vmux_ecs::EntityTargetOps(*provider).entity())
                .is_ok_and(|provider| provider.0.id() == "acp")
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert(StoreOperation);
        let key = OperationKey::from(request.0.clone());
        if key.provider.id() != "acp" {
            commands.entity(entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
            ));
            continue;
        }
        let id = key.item_id.trim();
        let Some((profile, agents_dir, catalog_entity, catalog_revision)) = active_catalog.clone()
        else {
            continue;
        };
        let agent = agents
            .iter()
            .find(|(agent, parent)| parent.parent() == catalog_entity && agent.id == id)
            .map(|(agent, _)| agent.clone());
        let Some(agent) = agent else {
            commands.entity(entity).insert((
                StoreOperation,
                OperationFinished,
                OperationFailed(format!("agent not in ACP registry: {id}")),
            ));
            continue;
        };
        let Ok(current) = stores.get(vmux_ecs::EntityTargetOps(*store).entity()) else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Prepare ACP tool {id}")),
                OperationBundle::try_new("acp.tool.prepare").unwrap(),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                package::PendingInstall {
                    agent,
                    version: None,
                    store: PackageStore::from(agents_dir.clone()),
                },
            ))
            .id();
        let message = if key.kind == OperationKind::Update {
            format!("{id} updated")
        } else {
            format!("{id} installed")
        };
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                StoreOperation,
                OperationRetained,
                OperationState::Running,
                Accepted::<R>(PhantomData),
                Preparation(native),
                Selection {
                    store_entity: vmux_ecs::EntityTargetOps(*store).entity(),
                    store: current.clone(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    profile,
                    agents: agents_dir,
                    catalog: Some((catalog_entity, catalog_revision)),
                    id: id.into(),
                    message,
                    release: !retained,
                },
            ));
    }
}

fn uninstall(
    requests: Populated<
        (
            Entity,
            &OperationSpec<UninstallRequest>,
            &ToolStoreTarget,
            &ToolProviderTarget,
            &OperationState,
            Has<OperationRetained>,
        ),
        (Without<Selection>, Without<OperationFinished>),
    >,
    profiles: Query<ActiveProfileQuery>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
    mut commands: Commands,
) {
    for (entity, request, store, provider, state, retained) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || !providers
                .get(vmux_ecs::EntityTargetOps(*provider).entity())
                .is_ok_and(|provider| provider.0.id() == "acp")
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert(StoreOperation);
        if request.0.provider.id() != "acp" {
            commands.entity(entity).insert((
                OperationFailed("tool provider does not match request".into()),
                OperationFinished,
            ));
            continue;
        }
        let name = match PackageName::try_from(request.0.id.trim()) {
            Ok(name) => name,
            Err(error) => {
                commands.entity(entity).insert((
                    StoreOperation,
                    OperationFinished,
                    OperationFailed(error.to_string()),
                ));
                continue;
            }
        };
        let Ok(current_profile) = profiles.single() else {
            continue;
        };
        let profile = current_profile.entity;
        let agents = current_profile.directories.0.agents();
        let Ok(current) = stores.get(vmux_ecs::EntityTargetOps(*store).entity()) else {
            continue;
        };
        let native = commands
            .spawn((
                Name::new(format!("Remove ACP tool {name}")),
                OperationBundle::try_new("acp.tool.remove").unwrap(),
                OperationRetained,
                OperationTarget::new(entity),
                package::ConfigurationPending,
                package::PendingRemoval {
                    store: PackageStore::from(agents.clone()),
                    name: name.clone(),
                },
            ))
            .id();
        commands
            .entity(entity)
            .remove::<vmux_tool::ExternalToolOperation>()
            .insert((
                StoreOperation,
                OperationRetained,
                OperationState::Running,
                Accepted::<UninstallRequest>(PhantomData),
                Removal(native),
                Selection {
                    store_entity: vmux_ecs::EntityTargetOps(*store).entity(),
                    store: current.clone(),
                    provider: vmux_ecs::EntityTargetOps(*provider).entity(),
                    profile,
                    agents,
                    catalog: None,
                    id: name.to_string(),
                    message: format!("{name} removed"),
                    release: !retained,
                },
            ));
    }
}
