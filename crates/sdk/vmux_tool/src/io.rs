use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{Operation, OperationAdmitted, OperationPolicy, OperationState};
use vmux_job::{JobSet, WorkerTaskRunning};

pub use crate::process::{Execute, ExecuteOutcome, ProcessIoPlugin};
pub use crate::storage::MAX_CONFIG_READ_BYTES;
pub use files::{
    BytesCopied, CopyFile, CopyFileOutcome, CreateDirectory, CreateDirectoryOutcome,
    DirectoryCreated, FileIdentity, FileIdentityError, MovePath, MovePathOutcome, ObservePath,
    ObservePathOutcome, PathFacts,
};
pub use fs::{
    DirectoryEntries, DirectoryEntry, DirectoryEntryType, ExecutableFacts, FileBytes,
    FindExecutable, FindExecutableOutcome, InspectLink, InspectLinkOutcome, LinkFacts,
    ReadDirectory, ReadDirectoryOutcome, ReadFile, ReadFileOutcome, WriteFile, WriteFileOutcome,
};
pub use links::{
    CleanupPath, CleanupPathOutcome, LinkPath, LinkPathOutcome, PathChanged, PathReceipt,
    PathReceiptCommit, PathReceiptStatus, UnlinkPath, UnlinkPathOutcome,
};

mod files;
mod fs;
mod links;

pub struct ObservationIoPlugin;

impl Plugin for ObservationIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            fs::FsIoPlugin,
            files::FilesIoPlugin,
            links::LinksIoPlugin,
            ProcessIoPlugin,
        ))
        .configure_sets(
            Update,
            (
                vmux_ecs::ToolOperationSet::Observe.in_set(crate::ToolTaskSet::Start),
                crate::observation::ObservationSet.in_set(vmux_ecs::ToolOperationSet::Observe),
            ),
        )
        .configure_sets(Update, JobSet::Submit.after(crate::ToolTaskSet::Start));
    }
}

#[derive(QueryData)]
pub(crate) struct PendingIoData<In: Component> {
    pub(crate) entity: Entity,
    pub(crate) job: &'static In,
    pub(crate) state: &'static OperationState,
    pub(crate) policy: Option<&'static OperationPolicy>,
    pub(crate) admitted: Has<OperationAdmitted>,
}

#[derive(QueryFilter)]
pub(crate) struct PendingIoFilter<Out: Component> {
    _operation: With<Operation>,
    _not_running: Without<WorkerTaskRunning<Out>>,
}

#[derive(QueryData)]
pub(crate) struct CleanupIoData {
    pub(crate) entity: Entity,
    pub(crate) state: &'static OperationState,
}

#[derive(QueryFilter)]
pub(crate) struct CleanupIoFilter<In: Component> {
    _operation: With<Operation>,
    _input: With<In>,
}
