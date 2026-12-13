use std::marker::PhantomData;
use std::path::PathBuf;
use vmux_tool::{ToolProviderTarget, ToolStoreTarget};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::profile::CurrentProfile;
use vmux_tool::{ToolProviderId, ToolStore};

use super::catalog::Package;
use super::catalog_runtime::{Catalog, Source as CatalogSource};
use super::{install_runtime as package, removal};

mod lifecycle;
mod routing;
#[cfg(test)]
mod tests;

pub(super) struct LspToolPlugin;

impl Plugin for LspToolPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<package::InstallPlugin>() {
            app.add_plugins(package::InstallPlugin);
        }
        app.add_plugins((
            removal::RemovePlugin,
            routing::RoutingPlugin,
            lifecycle::LifecyclePlugin,
        ));
    }
}

#[derive(Component)]
struct Accepted<R: Send + Sync + 'static>(PhantomData<R>);

#[derive(Component)]
struct Selection {
    store_entity: Entity,
    store: ToolStore,
    provider: Entity,
    profile: Entity,
    packages: PathBuf,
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
struct Done;

#[derive(SystemParam)]
struct Context<'w, 's> {
    profile: CurrentProfile<'w, 's>,
    stores: Query<'w, 's, &'static ToolStore>,
    providers: Query<'w, 's, &'static ToolProviderId>,
    catalogs: Query<'w, 's, (Entity, &'static Catalog, &'static CatalogSource)>,
    packages: Query<'w, 's, (Entity, &'static Package, &'static ChildOf)>,
}

impl Context<'_, '_> {
    fn catalog(&self) -> Option<(Entity, PathBuf, Entity, &Catalog)> {
        let profile = self.profile.entity()?;
        let packages = self.profile.paths()?.lsp();
        let (entity, catalog, source) = self.catalogs.single().ok()?;
        if !catalog.ready
            || catalog.loading
            || source.profile != Some(profile)
            || source.cache != packages.join("registries/registry.json")
        {
            return None;
        }
        Some((profile, packages, entity, catalog))
    }

    fn accepts(
        &self,
        selection: &Selection,
        store: Option<&ToolStoreTarget>,
        provider: Option<&ToolProviderTarget>,
    ) -> bool {
        if store.is_none_or(|store| {
            vmux_ecs::EntityTargetOps(*store).entity() != selection.store_entity
        }) || provider.is_none_or(|provider| {
            vmux_ecs::EntityTargetOps(*provider).entity() != selection.provider
        }) || self.stores.get(selection.store_entity).ok() != Some(&selection.store)
            || !self
                .providers
                .get(selection.provider)
                .is_ok_and(|provider| provider.0.id() == "lsp")
            || self.profile.entity() != Some(selection.profile)
            || self
                .profile
                .paths()
                .is_none_or(|paths| paths.lsp() != selection.packages)
        {
            return false;
        }
        if let Some((expected, revision)) = selection.catalog {
            let Ok((entity, catalog, source)) = self.catalogs.single() else {
                return false;
            };
            if entity != expected
                || catalog.revision != revision
                || !catalog.ready
                || source.profile != Some(selection.profile)
                || source.cache != selection.packages.join("registries/registry.json")
            {
                return false;
            }
        }
        true
    }
}
