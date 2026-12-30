use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::AsyncChannel;
use vmux_ecs::{OperationState, OperationTarget, WakeOnAddPlugin};
use vmux_os::installer::activation;
use vmux_os::installer::archive::ArchiveKind;
use vmux_os::installer::install_io::InstallIoPlugin;
use vmux_os::installer::package_path::{PackageName, PackagePath, Sha256Digest};
use vmux_os::installer::store::{PackageStore, Receipt};
use vmux_os::installer::temporary::TemporaryIoPlugin;

use self::jobs::{PackageJobsPlugin, Transferred};
use super::installer::ResolvedAgent;
use super::registry::RegistryAgent;

mod activate;
mod cleanup;
mod inspect;
pub(super) mod jobs;
mod plan;
mod removal;
mod stage;

pub(super) struct PackagePreparationPlugin;

impl Plugin for PackagePreparationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<InspectRequest>()
            .add_plugins((
                TemporaryIoPlugin,
                InstallIoPlugin,
                PackageJobsPlugin,
                plan::PlanPlugin,
                removal::RemovalPlugin,
                inspect::InspectPlugin,
                stage::StagePlugin,
                activate::ActivatePlugin,
                cleanup::CleanupPlugin,
            ))
            .add_plugins((
                WakeOnAddPlugin::<PendingInstall>::default(),
                WakeOnAddPlugin::<PendingRemoval>::default(),
            ))
            .add_observer(retire)
            .configure_sets(
                Update,
                (
                    PreparationPhase::Plan,
                    PreparationPhase::RemoveStart,
                    PreparationPhase::Observe,
                    PreparationPhase::RemoveFinish,
                    PreparationPhase::Inspect,
                    PreparationPhase::Stage,
                    PreparationPhase::Activate,
                )
                    .chain()
                    .in_set(PreparationSet)
                    .before(activation::ActivationSet)
                    .before(vmux_job::JobSet::Submit),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PreparationPhase {
    Plan,
    RemoveStart,
    Observe,
    RemoveFinish,
    Inspect,
    Stage,
    Activate,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct PreparationSet;

#[derive(Message)]
pub(super) struct InspectRequest {
    pub(super) agents: PathBuf,
    pub(super) id: String,
    pub(super) scopes: Vec<PathBuf>,
}

#[derive(Component, Clone)]
pub(super) struct PendingInstall {
    pub(super) agent: RegistryAgent,
    pub(super) version: Option<String>,
    pub(super) store: PackageStore,
}

#[derive(Component, Clone)]
pub(super) struct PendingRemoval {
    pub(super) store: PackageStore,
    pub(super) name: PackageName,
}

#[derive(Component)]
pub(super) struct Removed(pub(super) Result<(), String>);

#[derive(Component)]
struct Scopes(Vec<PathBuf>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Removing;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct RemovalRequested;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct LinksPlanned;

#[derive(Component)]
struct BinLink {
    path: PathBuf,
    expected: PathBuf,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Unlinking;

#[derive(Component)]
pub(super) struct Prepared(pub(super) Result<ResolvedAgent, String>);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct Released;

#[derive(Component)]
pub(super) struct ConfigurationPending;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct OwnerRetired;

#[derive(Component)]
struct StagingFor(Entity);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct RetiringStaging;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ClosingStaging;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct CleanupFailure;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct RetriedCleanup;

#[derive(Component)]
struct Binary;
#[derive(Component)]
struct Node;
#[derive(Component)]
struct Uv;

#[derive(Component)]
struct Plan {
    name: PackageName,
    url: String,
    checksum_url: Option<String>,
    digest: Option<Sha256Digest>,
    filename: String,
    kind: ArchiveKind,
    command: String,
    expected: Vec<PackagePath>,
    receipt: Receipt,
    launch: ResolvedAgent,
}

#[derive(Component)]
struct AgentReceipt(Receipt);

#[derive(Component)]
struct NpmConfig(PathBuf);

#[derive(Component, Clone)]
pub(super) struct Lease(pub(super) Vec<PathBuf>);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Inspecting;
#[derive(Component)]
struct ReceiptProbe;
#[derive(Component)]
struct FileProbe;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Observed;
#[derive(Component)]
struct ProbeFailure(String);
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Inspected;
#[derive(Component)]
struct FileReady(bool);
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Checksumming;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct StagingRequested;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Downloading;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Extracting;
#[derive(Component)]
struct Executing;
#[derive(Component)]
struct Executables;
#[derive(Component)]
struct ArtifactReceipt;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct ArtifactWritten;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Activating(Entity);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct RetriedRestore;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Ready;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Configuring;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct Publishing;
#[derive(Component)]
#[component(storage = "SparseSet")]
struct AgentWriting;

#[derive(Component)]
struct Transfer(AsyncChannel<Transferred>);

fn retire(
    trigger: On<Remove<OperationTarget>>,
    requests: Query<(), Or<(With<PendingInstall>, With<PendingRemoval>)>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    if requests.contains(entity)
        && let Ok(mut entity) = commands.get_entity(entity)
    {
        entity.try_insert((OwnerRetired, OperationState::Canceled));
    }
}

#[cfg(test)]
mod tests;
