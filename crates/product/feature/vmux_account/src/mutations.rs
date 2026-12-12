use crate::profile::{Binding, Failure};
#[cfg(feature = "profile-sync")]
use crate::sync::{CheckpointChange, ExpectedScope};
use bevy_app::App;
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::Uuid as Id;
use vmux_ecs::record::{Receipt, Record};

mod dispatch;
mod finalize;
mod intake;
mod stage;

pub(crate) struct MutationsPlugin;

impl bevy_app::Plugin for MutationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CreateRequest>()
            .add_message::<RenameRequest>()
            .add_message::<ImportProfileRequest>()
            .add_message::<RemoteRenameRequest>()
            .add_message::<LinkRequest>()
            .add_message::<SyncRequest>()
            .add_message::<MutationCompleted>()
            .add_message::<WriteRequest>()
            .add_message::<WriteCompleted>()
            .add_plugins((
                intake::IntakePlugin,
                stage::StagePlugin,
                dispatch::DispatchPlugin,
                finalize::FinalizePlugin,
            ));
    }
}

#[derive(Message)]
pub struct CreateRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub name: String,
}

#[derive(Message)]
pub struct RenameRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
}

#[derive(Message)]
pub(crate) struct ImportProfileRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    #[cfg(feature = "profile-sync")]
    pub scope: ExpectedScope,
    #[cfg(feature = "profile-sync")]
    pub checkpoint: CheckpointChange,
}

#[derive(Message)]
pub(crate) struct RemoteRenameRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub profile_id: Uuid,
    pub name: String,
    #[cfg(feature = "profile-sync")]
    pub scope: ExpectedScope,
    #[cfg(feature = "profile-sync")]
    pub checkpoint: CheckpointChange,
}

#[derive(Component)]
pub(crate) struct NoUpload;

#[derive(Message)]
pub struct LinkRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub account_id: Uuid,
    pub binding: Binding,
}

#[derive(Message)]
pub struct SyncRequest {
    pub root: Entity,
    pub operation_id: Uuid,
    pub account_id: Uuid,
    pub binding_revision: u64,
    pub profile_id: Uuid,
    pub enabled: bool,
}

#[derive(Message)]
pub struct MutationCompleted {
    pub root: Entity,
    pub operation_id: Uuid,
    pub result: Result<Receipt, Failure>,
    pub directory_id: Option<String>,
    pub created: bool,
}

impl MutationCompleted {
    pub(super) fn failed(root: Entity, id: &Id, failure: Failure, created: bool) -> Self {
        Self {
            root,
            operation_id: id.0.parse().unwrap_or_else(|_| Uuid::nil()),
            result: Err(failure),
            directory_id: None,
            created,
        }
    }
}

#[derive(Message, Clone)]
pub struct WriteRequest {
    pub entity: Entity,
    pub root: Entity,
    pub generation: u64,
    pub operation_id: Uuid,
    pub intent: String,
    pub target_id: Uuid,
    pub records: Vec<Record>,
    pub directory: Option<String>,
    pub exclusive: bool,
    #[cfg(feature = "profile-sync")]
    pub outbound: Option<crate::sync::Pending>,
    #[cfg(feature = "profile-sync")]
    pub scope: Option<ExpectedScope>,
    #[cfg(feature = "profile-sync")]
    pub checkpoint: Option<CheckpointChange>,
}

#[derive(Message)]
pub struct WriteCompleted {
    pub entity: Entity,
    pub result: Option<Result<Commit, WriteFailure>>,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub generation: u64,
    pub receipt: Receipt,
    pub replayed: bool,
}

pub enum WriteFailure {
    Conflict,
    Storage(String),
}

#[derive(Component)]
pub(crate) struct Initializing;

#[derive(Component)]
pub(super) struct Creation;

#[derive(Component)]
pub(crate) struct Proposal;

#[derive(Component)]
pub(crate) struct Target(pub(crate) Uuid);

#[derive(Component)]
pub(super) struct Prepared;

#[derive(Component)]
pub(super) struct Sent;

#[derive(Component)]
pub(crate) struct Writing;

#[derive(Component)]
pub(super) struct ExpectedBinding(pub(super) u64);

#[derive(Component)]
pub(crate) struct EnsureDirectory(pub(crate) String);

#[derive(Component)]
pub(super) struct AwaitReload(pub(super) Commit);

#[derive(Component)]
pub(super) struct Accepted(pub(super) Commit);
