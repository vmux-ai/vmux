use std::env;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncRuntimePlugin, AsyncTaskHandle};

use crate::dotfiles::DotfileLinkState;
use vmux_tool::io::PathReceipt;
use vmux_tool::{Store, ToolTaskSet};

mod admit;
mod adopt;
mod apply;
mod finish;
mod plan;
mod recover;
#[cfg(test)]
mod tests;

pub(crate) struct DotfileOperationsPlugin;

impl Plugin for DotfileOperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncRuntimePlugin::default(),
            admit::AdmitPlugin,
            adopt::AdoptPlugin,
            plan::PlanPlugin,
            apply::ApplyPlugin,
            recover::RecoverPlugin,
            finish::FinishPlugin,
        ))
        .configure_sets(
            Update,
            (
                Stage::Admit,
                Stage::Select,
                Stage::PlanInit,
                Stage::AdoptInit,
                Stage::PlanCollect,
                Stage::DiscoveryComplete,
                Stage::AdoptRelocated,
                Stage::Apply,
                Stage::Rollback,
                Stage::RestoreConfig,
                Stage::AdoptRollback,
                Stage::RevertLinks,
                Stage::CleanupPaths,
            )
                .chain()
                .in_set(ToolTaskSet::Start),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Stage {
    Admit,
    Select,
    PlanInit,
    AdoptInit,
    PlanCollect,
    DiscoveryComplete,
    AdoptRelocated,
    Apply,
    Rollback,
    RestoreConfig,
    AdoptRollback,
    RevertLinks,
    CleanupPaths,
}

#[derive(Component)]
pub(crate) struct Work {
    pub(crate) requester: Entity,
    store: Option<Entity>,
    retained: bool,
}

#[derive(Component, Clone)]
pub(crate) struct SharedReadLease {
    pub(crate) store: Store,
}

#[derive(Component)]
struct CapturedKind<R: Component>(PhantomData<R>);

#[derive(Component)]
struct CapturedPackage(String);

#[derive(Component)]
struct CapturedAdoptPath(PathBuf);

#[derive(Component)]
struct Accepted<R: Component>(PhantomData<R>);

#[derive(Component)]
struct Loading;

#[derive(Component)]
struct Loaded;

#[derive(Component)]
struct Planned;

#[derive(Component)]
struct Failure(String);

#[derive(Component)]
struct Names(Vec<String>);

#[derive(Component)]
struct Mutation;
#[derive(Component)]
struct RemoveLinks;
#[derive(Component)]
struct Enable;
#[derive(Component)]
struct Disable;
#[derive(Component)]
struct Before(vmux_tool::ToolsManifest);
#[derive(Component)]
struct Saving;
#[derive(Component)]
struct Saved;
#[derive(Component)]
struct Rollback;
#[derive(Component)]
struct RestoringConfig;
#[derive(Component)]
struct ConfigRestored;
#[derive(Component)]
struct ConfigPublished;
#[derive(Component)]
struct ConfigFailure(String);
#[derive(Component)]
struct RetryDelay(Duration);
#[derive(Component)]
struct RetryAlarm(AsyncTaskHandle);

#[derive(Component)]
struct NativePaths {
    packages: PathBuf,
    home: PathBuf,
    boundary: Option<PathBuf>,
}

impl TryFrom<&Store> for NativePaths {
    type Error = String;

    fn try_from(store: &Store) -> Result<Self, Self::Error> {
        let cwd = env::current_dir().map_err(|error| error.to_string())?;
        let packages = if store.paths.config_dir.join("tools/dotfiles").is_absolute() {
            store.paths.config_dir.join("tools/dotfiles")
        } else {
            cwd.join(store.paths.config_dir.join("tools/dotfiles"))
        };
        let home = if store.paths.home.is_absolute() {
            store.paths.home.to_path_buf()
        } else {
            cwd.join(&store.paths.home)
        };
        let isolated = vmux_profile::Environment::from(()).data_dir.is_some();
        let boundary = isolated.then(|| vmux_profile::Paths::current().shared_data());
        Ok(Self {
            packages,
            home,
            boundary,
        })
    }
}

#[derive(Component)]
struct CleanupFailed(String);
#[derive(Component)]
struct MutationFinished(usize);
#[derive(Component)]
struct ImportedCount(usize);
#[derive(Component)]
struct Adopting;
#[derive(Component)]
struct AdoptHome;
#[derive(Component)]
struct AdoptRoot;
#[derive(Component)]
struct AdoptInput;
#[derive(Component)]
struct AdoptHomePath(PathBuf);
#[derive(Component)]
struct AdoptStorePath(PathBuf);
#[derive(Component)]
struct MovingFile;
#[derive(Component, Default)]
struct MovementReceipt(PathReceipt);
#[derive(Component)]
struct Relocated;
#[derive(Component)]
struct ReturningFile;
#[derive(Component)]
struct ReturnedFile;
#[derive(Component)]
struct Changing;
#[derive(Component)]
struct Linking;
#[derive(Component)]
struct Unlinking;
#[derive(Component)]
struct Changed;
#[derive(Component)]
struct EffectDone;
#[derive(Component)]
struct Reverting;
#[derive(Component)]
struct Reverted;
#[derive(Component)]
struct ForwardReceipt(PathReceipt);
#[derive(Component)]
struct ReverseReceipt(PathReceipt);
#[derive(Component)]
struct CleaningPaths;
#[derive(Component)]
struct CleaningReversePaths;

#[derive(Component)]
struct Ready;

#[derive(Component)]
struct PackageRoot(PathBuf);

#[derive(Component)]
struct Package;

#[derive(Component)]
struct Directory {
    depth: usize,
}

#[derive(Component)]
struct DirectoryDone;

#[derive(Component, Default)]
struct EntryCount(usize);

#[derive(Component)]
struct File;

#[derive(Component)]
struct Source(PathBuf);

#[derive(Component)]
struct Target(PathBuf);

#[derive(Component)]
struct LinkState(DotfileLinkState);

#[derive(Component)]
struct Discovery;

#[derive(Component)]
struct DiscoveryOutput(Vec<String>);
