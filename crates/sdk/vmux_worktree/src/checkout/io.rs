use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning};

pub(super) use filesystem::{
    CanonicalParent, CanonicalParentOutcome, CreateDirectory, CreateDirectoryOutcome,
    DirectoryPaths, DirectoryPathsOutcome, ReadFile, ReadFileOutcome,
};
pub use filesystem::{Canonicalize, CanonicalizeOutcome, Inspect, InspectOutcome};
pub(super) use process::{
    Acquire, AcquireOutcome, Create, CreateOutcome, References, ReferencesOutcome, RemoveJournal,
    RemoveJournalOutcome, WriteJournal, WriteJournalOutcome,
};
pub use process::{Identify, IdentifyOutcome, RunCommand, RunCommandOutcome};

mod filesystem;
mod process;

pub(super) struct IoPlugin;

impl Plugin for IoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((filesystem::FilesystemIoPlugin, process::ProcessIoPlugin));
    }
}

pub type BlockingResultData<O> = (Option<&'static O>, Option<&'static BlockingTaskFailed<O>>);

pub type BlockingResultFilter<O> = Or<(With<O>, With<BlockingTaskFailed<O>>)>;

pub(super) type PendingIoData<In> = (Entity, &'static In, &'static OperationState);

pub(super) type PendingIoFilter<Out> = (With<Operation>, Without<BlockingTaskRunning<Out>>);
