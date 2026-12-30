use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_tool::Store;
#[cfg(test)]
use vmux_tool::{ProviderId, ToolProviderTarget, ToolStoreTarget};

#[cfg(test)]
use super::catalog::Package;
#[cfg(test)]
use super::catalog_runtime::{Catalog, Source as CatalogSource};
use super::removal;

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
    store: Store,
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
