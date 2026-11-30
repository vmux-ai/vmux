use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use bevy::app::{App, Plugin, Update};
use bevy::ecs::prelude::*;
use bevy::ecs::system::SystemParam;
use serde::{Deserialize, Serialize};
pub use vmux_ecs::store::{Phase, State};
use vmux_ecs::{OperationPlugin, Revision};

mod persist;
mod restore;
#[cfg(test)]
mod tests;

pub struct FoldPlugin;

impl Plugin for FoldPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub owner: Entity,
    pub path: PathBuf,
    pub generation: u64,
}

#[derive(Component)]
pub(crate) struct Scope(pub Ticket);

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

impl Collapsed {
    fn apply(&mut self, mutation: &Mutation) {
        for line in &mutation.expand {
            self.0.remove(line);
        }
        self.0.extend(&mutation.collapse);
    }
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

#[derive(SystemParam)]
pub struct Preferences<'w, 's> {
    roots: Query<'w, 's, (&'static Root, &'static Scope, Option<&'static Loaded>)>,
    records: Query<
        'w,
        's,
        (
            Entity,
            &'static FileId,
            &'static Collapsed,
            &'static Revision,
            &'static ChildOf,
        ),
        With<Record>,
    >,
}

impl Preferences<'_, '_> {
    pub fn ticket(&self, root: Entity) -> Option<&Ticket> {
        let (path, scope, _) = self.roots.get(root).ok()?;
        if path.0 != scope.0.path {
            return None;
        }
        Some(&scope.0)
    }

    pub fn ready(&self, ticket: &Ticket) -> bool {
        self.roots
            .get(ticket.owner)
            .is_ok_and(|(path, scope, loaded)| {
                path.0 == ticket.path && scope.0 == *ticket && loaded.is_some()
            })
    }

    pub fn get(&self, ticket: &Ticket, file: &Path) -> Option<(Entity, &Collapsed, &Revision)> {
        if !self.ready(ticket) {
            return None;
        }
        let mut found = None;
        for (entity, id, collapsed, revision, parent) in &self.records {
            if parent.parent() == ticket.owner && id.0 == file {
                if found.is_some() {
                    return None;
                }
                found = Some((entity, collapsed, revision));
            }
        }
        found
    }
}

#[derive(Resource, Default)]
struct Clock(u64);

impl Clock {
    fn next(&mut self, owner: Entity, path: &Path) -> Ticket {
        self.0 = self
            .0
            .checked_add(1)
            .expect("fold store generation exhausted");
        Ticket {
            owner,
            path: path.to_path_buf(),
            generation: self.0,
        }
    }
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
