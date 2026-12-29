use std::collections::BTreeSet;
use std::error;
use std::fmt;
use std::path::PathBuf;

use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{Cwd, EntityTarget, Revision};

use crate::{ProjectId, Snapshot};

#[vmux_ecs::system_set]
pub enum StoreSet {
    Load,
    Write,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Root(pub PathBuf);

#[derive(Component)]
pub struct Project;

#[derive(Component)]
pub struct Registered;

#[derive(Component)]
#[require(Disabled)]
#[component(on_remove = clear_disabled)]
pub struct Hidden;

#[derive(Component)]
#[require(Disabled)]
#[component(on_remove = clear_disabled)]
pub struct Archived;

fn clear_disabled(mut world: DeferredWorld, context: HookContext) {
    let entity = context.entity;
    world.commands().queue(move |world: &mut World| {
        if let Ok(mut entity) = world.get_entity_mut(entity)
            && !entity.contains::<Archived>()
            && !entity.contains::<Hidden>()
        {
            entity.remove::<Disabled>();
        }
    });
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Repository(pub Option<String>);

#[derive(Component)]
pub(super) struct LoadedDirectory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct Accepted {
    pub(super) operation: Entity,
    pub(super) owner: Entity,
    pub(super) directory: PathBuf,
}

#[derive(Component)]
pub struct LoadError(pub Error);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Conflict,
    Duplicate,
    InvalidName,
    NotFound,
    Unavailable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Conflict => formatter.write_str("project revision conflict"),
            Self::Duplicate => formatter.write_str("project already exists"),
            Self::InvalidName => formatter.write_str("invalid project name"),
            Self::NotFound => formatter.write_str("project is unavailable"),
            Self::Unavailable(error) => formatter.write_str(error),
        }
    }
}

impl error::Error for Error {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub owner: Entity,
    pub directory: PathBuf,
    pub generation: u64,
}

#[derive(Resource, Default)]
pub(super) struct Clock(pub(super) u64);

#[derive(Component)]
pub(super) struct LoadTicket(pub(super) Ticket);

#[derive(Component)]
pub(crate) struct Writing {
    pub(crate) ticket: Ticket,
    pub(crate) operation: Entity,
    pub(super) proposal: Entity,
}

#[derive(Component)]
pub(crate) struct Persisting(pub(crate) Ticket);

#[derive(Component)]
pub(super) struct Prepared {
    pub(super) ticket: Ticket,
    pub(super) operation: Entity,
    pub(super) requester: Entity,
}

#[derive(Component)]
pub(super) struct Proposal;

#[derive(Component)]
pub(super) struct RequestedProject(pub(super) ProjectId);

#[derive(Component)]
pub(super) struct SaveIntent;

#[derive(Component)]
pub(super) struct RemoveIntent;

#[derive(Component)]
pub(super) struct Archive(pub(super) bool);

#[derive(Component)]
pub(super) struct Dispatched;

#[derive(Component)]
pub(super) struct Aliasing;

#[derive(Component)]
pub(super) struct AliasesReady;

#[derive(Component)]
pub(super) struct HideAlias;

#[derive(Message, Clone)]
pub struct LoadRequest {
    pub ticket: Ticket,
}

#[derive(Message)]
pub struct LoadCompleted {
    pub ticket: Ticket,
    pub result: Result<Snapshot, Error>,
}

#[derive(Component, Clone)]
pub struct PendingProjectSave {
    pub root: PathBuf,
    pub project: ProjectSaved,
    pub expected: u64,
}

#[derive(Component, Clone)]
pub struct PendingProjectRemoval {
    pub root: PathBuf,
    pub url: String,
}

#[derive(Component, Clone)]
pub struct PendingProjectArchive {
    pub root: PathBuf,
    pub url: String,
    pub archived: bool,
}

#[derive(Message, Clone)]
pub struct ProjectSaved {
    pub root: PathBuf,
    pub id: ProjectId,
    pub directory: PathBuf,
    pub name: String,
    pub repository: Option<String>,
    pub revision: u64,
}

#[derive(Message)]
pub struct ProjectChanged {
    pub root: PathBuf,
}

#[derive(Message)]
pub struct WriteCompleted {
    pub requester: Entity,
    pub result: Result<Option<ProjectId>, Error>,
}

#[derive(Message)]
pub struct WriteTaskRequest {
    pub ticket: Ticket,
    pub snapshot: Snapshot,
}

#[derive(Message)]
pub struct AliasRequest {
    pub ticket: Ticket,
    pub directory: PathBuf,
}

#[derive(Message)]
pub struct AliasCompleted {
    pub ticket: Ticket,
    pub result: Result<Vec<PathBuf>, Error>,
}

#[derive(Message)]
pub struct WriteResult {
    pub ticket: Ticket,
    pub result: Result<BTreeSet<String>, Error>,
}

#[derive(bevy_ecs::query::QueryData)]
pub(super) struct ProposalData {
    pub(super) requested: &'static RequestedProject,
    pub(super) parent: &'static ChildOf,
    pub(super) name: Option<&'static Name>,
    pub(super) directory: Option<&'static Cwd>,
    pub(super) repository: Option<&'static Repository>,
    pub(super) revision: Option<&'static Revision>,
    pub(super) save: Has<SaveIntent>,
    pub(super) remove: Has<RemoveIntent>,
    pub(super) archive: Option<&'static Archive>,
    pub(super) target: Option<&'static EntityTarget<Project>>,
}
