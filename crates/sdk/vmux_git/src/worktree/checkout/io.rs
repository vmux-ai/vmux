use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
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

#[derive(QueryFilter)]
pub struct BlockingResultFilter<O: Component> {
    _filter: Or<(With<O>, With<BlockingTaskFailed<O>>)>,
}

pub(super) type PendingIoData<In> = (Entity, &'static In, &'static OperationState);

#[derive(QueryFilter)]
pub(super) struct PendingIoFilter<Out: Component> {
    _operation: With<Operation>,
    _not_running: Without<BlockingTaskRunning<Out>>,
}
