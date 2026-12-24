use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationAdmitted, OperationPolicy, OperationState};
use vmux_job::{BlockingTaskRunning, JobSet};

pub use crate::process::{Execute, ExecuteOutcome, ProcessIoPlugin};
pub use crate::storage::LocalFs;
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
    PathReceiptOps, UnlinkPath, UnlinkPathOutcome,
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

pub(crate) type PendingIo<'w, 's, In, Out> = Query<
    'w,
    's,
    (
        Entity,
        &'static In,
        &'static OperationState,
        Option<&'static OperationPolicy>,
        Has<OperationAdmitted>,
    ),
    (With<Operation>, Without<BlockingTaskRunning<Out>>),
>;

pub(crate) type CleanupIo<'w, 's, In> =
    Query<'w, 's, (Entity, &'static OperationState), (With<Operation>, With<In>)>;
