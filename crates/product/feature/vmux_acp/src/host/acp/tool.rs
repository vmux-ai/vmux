use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::OperationState;
use vmux_ecs::profile::ActiveProfileQuery;
use vmux_tool::state::{
    ToolInstallRequest, ToolOperationKey, ToolUninstallRequest, ToolUpdateRequest,
};
use vmux_tool::{
    ToolOperationFinished, ToolOperationRequest, ToolProviderId, ToolProviderTarget, ToolStore,
    ToolStoreTarget,
};

use super::registry::{Catalog, CatalogSource, RegistryAgent};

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
                    .before(vmux_artifact::activation::ActivationSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(
                Update,
                (
                    (
                        cancel::<ToolInstallRequest>,
                        cancel::<ToolUpdateRequest>,
                        cancel::<ToolUninstallRequest>,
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
    store: ToolStore,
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

#[derive(SystemParam)]
struct Context<'w, 's> {
    profiles: Query<'w, 's, ActiveProfileQuery>,
    stores: Query<'w, 's, &'static ToolStore>,
    providers: Query<'w, 's, &'static ToolProviderId>,
    catalogs: Query<'w, 's, (Entity, &'static Catalog, &'static CatalogSource)>,
    policy: Query<'w, 's, &'static crate::policy::AcpRegistryPolicy>,
    agents: Query<'w, 's, (&'static RegistryAgent, &'static ChildOf)>,
}

impl Context<'_, '_> {
    fn catalog(&self) -> Option<(Entity, PathBuf, Entity, &Catalog)> {
        let current = self.profiles.single().ok()?;
        let profile = current.entity;
        let agents = current.directories.0.agents();
        let (entity, catalog, source) = self.catalogs.single().ok()?;
        let policy = self.policy.single().ok()?;
        if !catalog.ready
            || catalog.loading
            || source.profile != Some(profile)
            || source.cache != agents.join("registry.json")
            || source.url != policy.url
        {
            return None;
        }
        Some((profile, agents, entity, catalog))
    }

    fn accepts(
        &self,
        selection: &Selection,
        store: Option<&ToolStoreTarget>,
        provider: Option<&ToolProviderTarget>,
    ) -> bool {
        let current = self.profiles.single().ok();
        if store.is_none_or(|store| {
            vmux_ecs::EntityTargetOps(*store).entity() != selection.store_entity
        }) || provider.is_none_or(|provider| {
            vmux_ecs::EntityTargetOps(*provider).entity() != selection.provider
        }) || self.stores.get(selection.store_entity).ok() != Some(&selection.store)
            || !self
                .providers
                .get(selection.provider)
                .is_ok_and(|provider| provider.0.id() == "acp")
            || current.as_ref().map(|profile| profile.entity) != Some(selection.profile)
            || current
                .as_ref()
                .is_none_or(|profile| profile.directories.0.agents() != selection.agents)
        {
            return false;
        }
        if let Some((expected, revision)) = selection.catalog {
            let Ok((entity, catalog, source)) = self.catalogs.single() else {
                return false;
            };
            let Ok(policy) = self.policy.single() else {
                return false;
            };
            if entity != expected
                || catalog.revision != revision
                || !catalog.ready
                || source.profile != Some(selection.profile)
                || source.cache != selection.agents.join("registry.json")
                || source.url != policy.url
            {
                return false;
            }
        }
        true
    }
}

fn cancel<R: Clone + Send + Sync + 'static>(
    mut operations: Query<
        (
            &Selection,
            Option<&ToolOperationRequest<R>>,
            Option<&ToolStoreTarget>,
            Option<&ToolProviderTarget>,
            &mut OperationState,
            Option<&Preparation>,
            Option<&Removal>,
        ),
        With<Accepted<R>>,
    >,
    context: Context,
    mut commands: Commands,
) where
    ToolOperationKey: From<R>,
{
    for (selection, request, store, provider, mut state, preparation, removal) in &mut operations {
        let valid_request = request.is_some_and(|request| {
            let key = ToolOperationKey::from(request.0.clone());
            key.item_id.trim() == selection.id && key.provider.id() == "acp"
        });
        if !context.accepts(selection, store, provider) || !valid_request {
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
    owners: Query<(&Configuration, &OperationState, Has<ToolOperationFinished>), With<Selection>>,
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
