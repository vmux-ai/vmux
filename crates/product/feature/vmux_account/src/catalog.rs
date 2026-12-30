use std::path::PathBuf;

use bevy_app::App;
use bevy_ecs::prelude::*;
pub use vmux_contract::account::{Error, Location, RetryRequest, Root, Selection};
use vmux_ecs::record::Record;
use vmux_ecs::{Order, Revision};
use vmux_profile::Profile as Directory;

mod adoption;
mod loading;

pub(crate) struct CatalogPlugin;

impl bevy_app::Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ReadRequest>()
            .add_message::<ReadCompleted>()
            .add_message::<RetryRequest>()
            .add_plugins((loading::LoadingPlugin, adoption::AdoptionPlugin));
    }
}

#[derive(Bundle)]
pub struct RootBundle {
    pub root: Root,
    pub name: Name,
    pub location: Location,
    pub selection: Selection,
    pub revision: Revision,
    pub order: Order,
}

impl<P: Into<PathBuf>> From<(P, &str)> for RootBundle {
    fn from((data, active): (P, &str)) -> Self {
        Self {
            root: Root,
            name: Name::new("Account store"),
            location: Location(data.into()),
            selection: Selection(String::from(Directory::named(active))),
            revision: Revision(0),
            order: Order(0),
        }
    }
}

#[derive(Message)]
pub struct ReadRequest {
    pub entity: Entity,
    pub root: Entity,
}

#[derive(Message)]
pub struct ReadCompleted {
    pub entity: Entity,
    pub result: Option<Result<Loaded, String>>,
}

pub struct Loaded {
    pub generation: u64,
    pub records: Vec<Record>,
    pub directories: Vec<DirectoryObservation>,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct DirectoryObservation {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Component)]
pub(super) struct Load;

#[derive(Component)]
pub(super) struct Fresh;

#[derive(Component)]
pub(super) struct Observed;

#[derive(Component)]
pub(super) struct ReadGeneration(pub(super) u64);
