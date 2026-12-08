use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::tasks::Task;

use crate::dotfiles::DotfileLinkState;
use crate::io::PathReceipt;
use crate::{ToolStore, ToolTaskSet};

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
struct Work {
    requester: Entity,
    store: Option<Entity>,
    retained: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct DotfileDrain<'w, 's> {
    work: Query<'w, 's, &'static Work>,
}

impl DotfileDrain<'_, '_> {
    pub(crate) fn is_drained(&self, requester: Entity) -> bool {
        !self.work.iter().any(|work| work.requester == requester)
    }
}

#[derive(Component, Clone)]
pub(crate) struct SharedReadLease {
    pub(crate) store: ToolStore,
}

#[derive(Component)]
#[allow(unknown_lints, vmux_ecs_ownership)]
struct Captured<R: Component>(R);

#[derive(Component)]
struct Accepted<R: Component>(PhantomData<R>);

#[derive(Component)]
struct Loading;

#[derive(Component)]
struct Loaded;

#[derive(Component)]
struct Selected;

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
struct Before(crate::ToolsManifest);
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
struct RetryAlarm(Task<()>);

#[derive(Component)]
struct NativePaths {
    packages: PathBuf,
    home: PathBuf,
    boundary: Option<PathBuf>,
}

impl NativePaths {
    fn capture(store: &ToolStore) -> Result<Self, String> {
        let cwd = std::env::current_dir().map_err(|error| error.to_string())?;
        let packages = if crate::ToolStoreOps(store).dotfiles_dir().is_absolute() {
            crate::ToolStoreOps(store).dotfiles_dir()
        } else {
            cwd.join(crate::ToolStoreOps(store).dotfiles_dir())
        };
        let home = if crate::ToolStoreOps(store).home().is_absolute() {
            crate::ToolStoreOps(store).home().to_path_buf()
        } else {
            cwd.join(crate::ToolStoreOps(store).home())
        };
        let isolated = std::env::var_os("VMUX_DATA_DIR").is_some_and(|value| !value.is_empty());
        let boundary = isolated.then(|| vmux_profile::ProfilePaths::current().shared_data());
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

struct PackageOps<'a>(#[allow(dead_code)] &'a Package);

impl PackageOps<'_> {
    fn valid(name: &str) -> bool {
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.starts_with('.')
            && !name.contains(['/', '\\'])
    }
}
