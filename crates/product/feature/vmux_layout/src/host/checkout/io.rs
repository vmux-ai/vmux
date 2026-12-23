use bevy::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_git::worktree::WorktreeCommand;
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning, JobPlugin};

pub(super) use filesystem::{
    CanonicalParent, CanonicalParentOutcome, CreateDirectory, CreateDirectoryOutcome,
    DirectoryPaths, DirectoryPathsOutcome, ReadFile, ReadFileOutcome,
};
pub(crate) use filesystem::{Canonicalize, CanonicalizeOutcome, Inspect, InspectOutcome};
pub(super) use process::{
    Acquire, AcquireOutcome, Create, CreateOutcome, References, ReferencesOutcome, RemoveJournal,
    RemoveJournalOutcome, WriteJournal, WriteJournalOutcome,
};
pub(crate) use process::{Identify, IdentifyOutcome};

mod filesystem;
mod process;

pub(super) struct IoPlugin;

impl Plugin for IoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<WorktreeCommand>::default(),
            filesystem::FilesystemIoPlugin,
            process::ProcessIoPlugin,
        ));
    }
}

pub(crate) type BlockingResult<'w, 's, O> = Query<
    'w,
    's,
    (Option<&'static O>, Option<&'static BlockingTaskFailed<O>>),
    Or<(With<O>, With<BlockingTaskFailed<O>>)>,
>;

pub(super) type PendingIo<'w, 's, In, Out> = Query<
    'w,
    's,
    (Entity, &'static In, &'static OperationState),
    (With<Operation>, Without<BlockingTaskRunning<Out>>),
>;
