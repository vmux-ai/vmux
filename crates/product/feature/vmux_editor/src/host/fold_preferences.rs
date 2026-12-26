use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::Revision;
pub use vmux_ecs::store::{
    Phase, State, StoreScope as Scope, StoreTicket as Ticket, StoreTicketClock as Clock,
};

mod persist;
mod restore;
#[cfg(test)]
mod tests;

pub struct FoldPlugin;

impl Plugin for FoldPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .add_message::<LoadRequest>()
            .add_message::<LoadCompleted>()
            .add_message::<UpdateRequest>()
            .add_message::<RetryRequest>()
            .add_message::<SaveRequest>()
            .add_message::<SaveCompleted>()
            .configure_sets(
                Update,
                (
                    FoldSet::Restore,
                    FoldSet::Mutate,
                    FoldSet::Save,
                    FoldSet::Project,
                )
                    .chain(),
            )
            .add_plugins((restore::RestorePlugin, persist::PersistPlugin));
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(State)]
pub struct Root(pub PathBuf);

#[derive(Component)]
pub struct Loaded;

#[derive(Component)]
#[require(Revision)]
pub struct Record;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileId(pub PathBuf);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct Collapsed(pub BTreeSet<u32>);

#[derive(Message, Clone)]
pub struct UpdateRequest {
    pub ticket: Ticket,
    pub file: FileId,
    pub mutation: Mutation,
}

#[derive(Clone)]
pub struct Mutation {
    pub collapse: BTreeSet<u32>,
    pub expand: BTreeSet<u32>,
}

#[derive(Message, Clone)]
pub struct RetryRequest(pub Ticket);

#[derive(Message, Clone)]
pub struct LoadRequest(pub Ticket);

#[derive(Message)]
pub struct LoadCompleted {
    pub ticket: Ticket,
    pub result: Result<Snapshot, String>,
}

#[derive(Message, Clone)]
pub struct SaveRequest {
    pub ticket: Ticket,
    pub operation: Entity,
    pub revision: u64,
    pub snapshot: Snapshot,
}

#[derive(Message)]
pub struct SaveCompleted {
    pub ticket: Ticket,
    pub operation: Entity,
    pub revision: u64,
    pub result: Result<(), String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub files: BTreeMap<String, Vec<u32>>,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldSet {
    Restore,
    Mutate,
    Save,
    Project,
}

#[derive(Component)]
struct Loading(Ticket);

#[derive(Component)]
struct Saving {
    operation: Entity,
    ticket: Ticket,
    revision: u64,
}

#[derive(Component)]
struct Accepted(Ticket);

#[derive(Component)]
struct Retry;

#[derive(Component)]
struct Reload;
