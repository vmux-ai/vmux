use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::activation;
use vmux_artifact::archive::ArchiveKind;
use vmux_artifact::download::RemoteArtifact;
use vmux_artifact::package_path::{PackageName, PackagePath, Sha256Digest};
use vmux_artifact::store::{PackageStore, Receipt};
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::JobPlugin;

use super::installer::ResolvedAgent;
use super::registry::RegistryAgent;
use crate::driver::package::{
    CloseStaging, CreateStaging, Download, Exists, Extract, MakeExecutable,
    Remove as RemovePackage, Transferred, Unlink, WriteReceipt,
};

mod activate;
mod cleanup;
mod inspect;
mod plan;
mod removal;
mod stage;

pub(super) struct PackagePreparationPlugin;

impl Plugin for PackagePreparationPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_tool::io::ObservationIoPlugin>() {
            app.add_plugins(vmux_tool::io::ObservationIoPlugin);
        }
        if !app.is_plugin_added::<activation::PackageActivationPlugin>() {
            app.add_plugins(activation::PackageActivationPlugin);
        }
        if !app.is_plugin_added::<JobPlugin<CreateStaging>>() {
            app.add_plugins(JobPlugin::<CreateStaging>::default());
        }
        if !app.is_plugin_added::<JobPlugin<CloseStaging>>() {
            app.add_plugins(JobPlugin::<CloseStaging>::default());
        }
        if !app.is_plugin_added::<JobPlugin<RemovePackage>>() {
            app.add_plugins(JobPlugin::<RemovePackage>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Unlink>>() {
            app.add_plugins(JobPlugin::<Unlink>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Download>>() {
            app.add_plugins(JobPlugin::<Download>::default());
        }
        if !app.is_plugin_added::<JobPlugin<Extract>>() {
            app.add_plugins(JobPlugin::<Extract>::default());
        }
        if !app.is_plugin_added::<JobPlugin<MakeExecutable>>() {
            app.add_plugins(JobPlugin::<MakeExecutable>::default());
        }
        if !app.is_plugin_added::<JobPlugin<WriteReceipt>>() {
            app.add_plugins(JobPlugin::<WriteReceipt>::default());
        }
        app.add_message::<InspectRequest>()
            .add_plugins((
                JobPlugin::<Exists>::default(),
                plan::PlanPlugin,
                removal::RemovalPlugin,
                inspect::InspectPlugin,
                stage::StagePlugin,
                activate::ActivatePlugin,
                cleanup::CleanupPlugin,
            ))
            .add_observer(wake::<Request>)
            .add_observer(wake::<RemoveRequest>)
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
pub(super) struct Request {
    pub(super) agent: RegistryAgent,
    pub(super) version: Option<String>,
    pub(super) store: PackageStore,
}

#[derive(Component, Clone)]
pub(super) struct RemoveRequest {
    pub(super) store: PackageStore,
    pub(super) name: PackageName,
}

#[derive(Component)]
pub(super) struct Removed(pub(super) Result<(), String>);

#[derive(Component)]
struct Scopes(Vec<PathBuf>);

#[derive(Component)]
struct Removing;

#[derive(Component)]
struct RemovalRequested;

#[derive(Component)]
struct LinksPlanned;

#[derive(Component)]
struct BinLink {
    path: PathBuf,
    expected: PathBuf,
}

#[derive(Component)]
struct Unlinking;

#[derive(Component)]
pub(super) struct Prepared(pub(super) Result<ResolvedAgent, String>);

#[derive(Component)]
pub(super) struct Released;

#[derive(Component)]
pub(super) struct ConfigurationPending;

#[derive(Component)]
struct OwnerRetired;

#[derive(Component)]
struct StagingFor(Entity);

#[derive(Component)]
struct RetiringStaging;

#[derive(Component)]
struct ClosingStaging;

#[derive(Component)]
struct CleanupFailure;

#[derive(Component)]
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

struct PlanOps<'a>(&'a Plan);

impl PlanOps<'_> {
    fn artifact(&self, digest: Sha256Digest) -> RemoteArtifact {
        RemoteArtifact::new(self.0.url.clone(), digest)
    }
}

#[derive(Component)]
struct AgentReceipt(Receipt);

#[derive(Component)]
struct NpmConfig(PathBuf);

#[derive(Component, Clone)]
pub(super) struct Lease(pub(super) Vec<PathBuf>);

#[derive(Component)]
struct Inspecting;
#[derive(Component)]
struct ReceiptProbe;
#[derive(Component)]
struct FileProbe;
#[derive(Component)]
struct Observed;
#[derive(Component)]
struct ProbeFailure(String);
#[derive(Component)]
struct Inspected;
#[derive(Component)]
struct FileReady(bool);
#[derive(Component)]
struct Checksumming;
#[derive(Component)]
struct StagingRequested;
#[derive(Component)]
struct Downloading;
#[derive(Component)]
struct Extracting;
#[derive(Component)]
struct Executing;
#[derive(Component)]
struct Executables;
#[derive(Component)]
struct ArtifactReceipt;
#[derive(Component)]
struct ArtifactWritten;
#[derive(Component)]
struct Activating(Entity);

#[derive(Component)]
struct RetriedRestore;

#[derive(Component)]
struct Ready;
#[derive(Component)]
struct Configuring;
#[derive(Component)]
struct Publishing;
#[derive(Component)]
struct AgentWriting;

#[derive(Component)]
struct Transfer(crossbeam_channel::Receiver<Transferred>);

fn wake<R: Component>(_: On<Add<R>>, wake: Option<Res<vmux_ecs::JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn retire(
    trigger: On<Remove<OperationTarget>>,
    requests: Query<(), Or<(With<Request>, With<RemoveRequest>)>>,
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
