use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

pub(crate) use crate::core::{repository, worktree};
use crate::host::repository_provision::RepositoryProvisionPlugin;
use crate::host::watch::WatchPlugin;
#[cfg(feature = "ui")]
pub use controller::GIT_COMMAND_IDS;
pub use read::SourceIdentity as RepositorySource;
#[cfg(feature = "ui")]
pub use repository_picker::{RepositoryDirectoryPickRequest, RepositoryDirectoryPicked};
pub use repository_provision::{
    RepositoryProvisionCompleted, RepositoryProvisionOperation, RepositoryProvisionRequest,
};
#[cfg(feature = "ui")]
pub use review_plugin::GitReviewPlugin;
pub use runtime::{GitTask, Runtime};
pub use watch::{
    RepoInfoCache, RepoInfoCached, RepoInfoLeaseReleased, RepoInfoPathsObserved, RepoInfoSnapshot,
};

#[cfg(feature = "ui")]
mod catalog;
#[cfg(feature = "ui")]
mod changes;
#[cfg(feature = "ui")]
mod controller;
#[cfg(feature = "ui")]
mod diff;
#[cfg(feature = "ui")]
mod directory;
#[cfg(feature = "ui")]
mod job;
#[cfg(feature = "ui")]
mod job_runner;
mod read;
#[cfg(feature = "ui")]
mod repository_picker;
mod repository_provision;
#[cfg(feature = "ui")]
mod repository_summary;
#[cfg(feature = "ui")]
mod review;
#[cfg(feature = "ui")]
mod review_plugin;
mod runtime;
#[cfg(feature = "ui")]
mod state;
#[cfg(feature = "ui")]
mod status;
pub(crate) mod watch;

pub struct GitPlugin;

impl Plugin for GitPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Runtime>()
            .configure_sets(
                Update,
                (
                    GitUpdateSet::Watch,
                    GitUpdateSet::Status,
                    GitUpdateSet::Catalog,
                    GitUpdateSet::Diff,
                    GitUpdateSet::Jobs,
                )
                    .chain(),
            )
            .add_plugins((WatchPlugin, RepositoryProvisionPlugin));
    }
}

#[vmux_ecs::system_set]
pub(super) enum GitUpdateSet {
    Watch,
    Status,
    Catalog,
    Diff,
    Jobs,
}
