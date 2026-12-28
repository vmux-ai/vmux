use std::marker::PhantomData;
use std::path::PathBuf;
use vmux_tool::{ToolProviderTarget, ToolStoreTarget};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_profile::ActiveProfileQuery;
use vmux_tool::{ToolProviderId, ToolStore};

use super::catalog::Package;
use super::catalog_runtime::{Catalog, Source as CatalogSource};
use super::removal;
use super::store::{PackageLayout, PackageStore};

mod lifecycle;
mod routing;
#[cfg(test)]
mod tests;

pub(super) struct LspToolPlugin;

impl Plugin for LspToolPlugin {
    fn build(&self, app: &mut App) {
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
    profiles: Query<'w, 's, ActiveProfileQuery>,
    stores: Query<'w, 's, &'static ToolStore>,
    providers: Query<'w, 's, &'static ToolProviderId>,
    catalogs: Query<'w, 's, (Entity, &'static Catalog, &'static CatalogSource)>,
    packages: Query<'w, 's, (Entity, &'static Package, &'static ChildOf)>,
}

impl Context<'_, '_> {
    fn catalog(&self) -> Option<(Entity, PathBuf, Entity, &Catalog)> {
        let current = self.profiles.single().ok()?;
        let profile = current.entity;
        let packages = current.directories.0.lsp();
        let (entity, catalog, source) = self.catalogs.single().ok()?;
        if !catalog.ready
            || catalog.loading
            || source.profile != Some(profile)
            || source.cache != PackageLayout::from(&PackageStore::from(&packages)).catalog_path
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
        let current = self.profiles.single().ok();
        if store.is_none_or(|store| {
            vmux_ecs::EntityTargetOps(*store).entity() != selection.store_entity
        }) || provider.is_none_or(|provider| {
            vmux_ecs::EntityTargetOps(*provider).entity() != selection.provider
        }) || self.stores.get(selection.store_entity).ok() != Some(&selection.store)
            || !self
                .providers
                .get(selection.provider)
                .is_ok_and(|provider| provider.0.id() == "lsp")
            || current.as_ref().map(|p| p.entity) != Some(selection.profile)
            || current
                .as_ref()
                .is_none_or(|p| p.directories.0.lsp() != selection.packages)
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
                || source.cache
                    != PackageLayout::from(&PackageStore::from(&selection.packages)).catalog_path
            {
                return false;
            }
        }
        true
    }
}
