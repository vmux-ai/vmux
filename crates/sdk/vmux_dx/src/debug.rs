use std::fs::Metadata;
use std::path::PathBuf;
use std::process::Output;
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::bundle::{Bundle as EcsBundle, BundleFromComponents};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, Order};
use vmux_job::JobSet;

pub use io_job::DebugIoJobPlugin;
pub use publish::Publish;
pub use queries::Facts;
pub use requests::{
    Acquire, Bundle, Capacity, Clear, Compile, Invoke, ResolveIdentity, Run, Sign, Snapshot, Stop,
    Tool,
};

use crate::Step;
use crate::cargo::CargoPlugin;
use crate::environment::ProcessEnvironment;
use crate::execution::Failure;
use crate::local::Entry as LocalEntry;
use crate::product::ProductMetadata;
use crate::project_config::DxProjectConfig;
use crate::target_lock::TargetLock;
use crate::temporary::Temporary;
use crate::tui::{ArtifactObserved, Notice};
use jobs::{
    AcquireTarget, AcquiredLock, CaptureOutput, CloneExecutable, CopyFile, CreateDirectory,
    CreateTemporary, DirectoryEntries, Done, FileBytes, FileDigest, HashFile, HashInput,
    InspectPath, LinkPath, PathMetadata, Pending, PendingValue, ProbeOutput, ProbeProcess, Process,
    ProcessValue, ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, RunProcess,
    SpawnProcess, TemporaryValue, ToolOutput, WriteFile,
};
use queries::{ActiveRequest, RequestRow};
use requests::RunPhase;
use state::{After, EntriesSlot, Optional, PathSlot};

mod assembly;
mod commands;
mod credentials;
mod drain;
mod fingerprint;
pub(crate) mod fs_jobs;
mod io_job;
pub mod jobs;
mod launch;
mod layout;
mod lifecycle;
mod linking;
mod maintenance;
mod probe;
pub(crate) mod process_jobs;
mod publish;
mod queries;
mod readiness;
#[cfg(test)]
mod readiness_tests;
mod requests;
mod signing;
mod state;

pub struct DebugPlugin;

impl bevy_app::Plugin for DebugPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
            .add_message::<Notice>()
            .add_message::<ArtifactObserved>()
            .add_observer(wake_on_io)
            .add_plugins((
                (
                    CargoPlugin,
                    publish::PublishPlugin,
                    readiness::ReadinessPlugin,
                ),
                (
                    DebugIoJobPlugin::<CaptureOutput, Output, ToolOutput>::default(),
                    DebugIoJobPlugin::<ProbeProcess, Result<Output, Failure>, ProbeOutput>::default(),
                    DebugIoJobPlugin::<HashInput, Output, ToolOutput>::default(),
                    DebugIoJobPlugin::<RemoveDirectory, (), Done>::default(),
                    DebugIoJobPlugin::<CloneExecutable, (), Done>::default(),
                    DebugIoJobPlugin::<SpawnProcess, Arc<Process>, ProcessValue>::default(),
                    DebugIoJobPlugin::<RunProcess, (), Done>::default(),
                    DebugIoJobPlugin::<ReadFile, Vec<u8>, FileBytes>::default(),
                    DebugIoJobPlugin::<HashFile, String, FileDigest>::default(),
                ),
                (
                    DebugIoJobPlugin::<InspectPath, Option<Metadata>, PathMetadata>::default(),
                    DebugIoJobPlugin::<ReadDirectory, Vec<(PathBuf, Metadata)>, DirectoryEntries>::default(),
                    DebugIoJobPlugin::<CreateDirectory, (), Done>::default(),
                    DebugIoJobPlugin::<CopyFile, (), Done>::default(),
                    DebugIoJobPlugin::<RemoveFile, (), Done>::default(),
                    DebugIoJobPlugin::<LinkPath, (), Done>::default(),
                    DebugIoJobPlugin::<WriteFile, Arc<Pending>, PendingValue>::default(),
                    DebugIoJobPlugin::<RenamePath, (), Done>::default(),
                    DebugIoJobPlugin::<CreateTemporary, Arc<Temporary>, TemporaryValue>::default(),
                    DebugIoJobPlugin::<AcquireTarget, Arc<TargetLock>, AcquiredLock>::default(),
                ),
                (
                    lifecycle::LifecyclePlugin,
                    drain::DrainPlugin,
                    credentials::CredentialsPlugin,
                    maintenance::MaintenancePlugin,
                    layout::LayoutPlugin,
                    assembly::AssemblyPlugin,
                    probe::ProbePlugin,
                    launch::LaunchPlugin,
                    fingerprint::FingerprintPlugin,
                    signing::SigningPlugin,
                    linking::LinkingPlugin,
                    commands::CommandsPlugin,
                ),
            ))
            .configure_sets(
                Update,
                (
                    Stage::Collect,
                    Stage::Decide,
                    Stage::Admit,
                    Stage::Submit,
                    Stage::Release,
                )
                    .chain()
                    .in_set(JobSet::Apply)
                    .after(crate::Stage::Execute),
            )
            .configure_sets(
                Update,
                (
                    DecideStage::Prepare,
                    DecideStage::Start,
                    DecideStage::Readiness,
                    DecideStage::Execute,
                    DecideStage::Wake,
                )
                    .chain()
                    .in_set(Stage::Decide),
            )
            .configure_sets(
                Update,
                (
                    (
                        DecideStep::Start,
                        DecideStep::Credentials,
                        DecideStep::Maintenance,
                        DecideStep::Layout,
                        DecideStep::Assembly,
                        DecideStep::Probe,
                        DecideStep::Candidates,
                    )
                        .chain(),
                    (
                        DecideStep::Stop,
                        DecideStep::Fingerprint,
                        DecideStep::Signing,
                        DecideStep::Linking,
                        DecideStep::Commands,
                    )
                        .chain(),
                )
                    .chain()
                    .in_set(DecideStage::Start),
            )
            .add_systems(
                Update,
                (inspect_package, collect_local_entries)
                    .chain()
                    .in_set(DecideStep::Candidates),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    Collect,
    Decide,
    Admit,
    Submit,
    Release,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DecideStage {
    Prepare,
    Start,
    Readiness,
    Execute,
    Wake,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum DecideStep {
    Start,
    Credentials,
    Maintenance,
    Layout,
    Assembly,
    Probe,
    Candidates,
    Stop,
    Fingerprint,
    Signing,
    Linking,
    Commands,
}

#[derive(Component, Default)]
pub struct Io;

#[derive(Component)]
pub(super) struct Admitted;

#[derive(Component)]
pub(super) struct Queued;

#[derive(Component, Default)]
#[require(Step)]
pub struct Work;

#[derive(EntityEvent)]
pub struct Requested<T: Component> {
    pub entity: Entity,
    pub request: T,
}

#[derive(Component)]
pub struct Captured {
    pub root: Entity,
    pub attempt: u64,
}

#[derive(Component)]
pub struct Lease(pub Option<Arc<TargetLock>>);

#[derive(Component, Clone, Copy)]
pub struct Root(pub(super) Entity);

#[derive(Component, Clone, Copy)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub struct Sequence(pub(super) u32);

#[derive(Bundle)]
pub struct IoRequest<J: Component, R: EcsBundle + BundleFromComponents> {
    operation: OperationBundle,
    io: Io,
    job: J,
    role: R,
    order: Order,
    parent: ChildOf,
    after: After,
    optional: Optional,
}

impl<J: Component, R: EcsBundle + BundleFromComponents>
    From<(&mut Sequence, Entity, Option<Entity>, J, R)> for IoRequest<J, R>
{
    fn from(
        (sequence, owner, previous, job, role): (&mut Sequence, Entity, Option<Entity>, J, R),
    ) -> Self {
        Self::from((sequence, owner, previous, job, role, false))
    }
}

impl<J: Component, R: EcsBundle + BundleFromComponents>
    From<(&mut Sequence, Entity, Option<Entity>, J, R, bool)> for IoRequest<J, R>
{
    fn from(
        (sequence, owner, previous, job, role, optional): (
            &mut Sequence,
            Entity,
            Option<Entity>,
            J,
            R,
            bool,
        ),
    ) -> Self {
        let order = Order(sequence.0);
        sequence.0 += 1;
        Self {
            operation: OperationBundle::named("dx.debug.io"),
            io: Io,
            job,
            role,
            order,
            parent: ChildOf(owner),
            after: After(previous),
            optional: Optional(optional),
        }
    }
}

fn wake_on_io(_: On<Add<Io>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

#[derive(Component)]
pub struct Complete;

#[derive(Component, Clone)]
pub struct Failed(pub Failure);

fn inspect_package(
    mut requests: Query<RequestRow<Run, RunPhase>, ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
        );
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }
        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || !(profile != "local" && profile != "dev") {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let config = match DxProjectConfig::try_from(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(error.to_string())));
                continue;
            }
        };
        if !bool::from(&config.targets) {
            match facts.get::<_, PathSlot>(entity) {
                Some(PathMetadata(None)) => *phase = RunPhase::Missing,
                Some(PathMetadata(Some(metadata))) if metadata.is_file() => {
                    *phase = RunPhase::Execute;
                }
                Some(PathMetadata(Some(_))) => {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Release binary target is not a regular file",
                    )));
                    continue;
                }
                None => continue,
            }
            if *phase != previous_phase {
                wake.0.wake_by_ref();
            }
            continue;
        }
        if let Err(error) = ProductMetadata::try_from((&settings.0, &checkout.root)) {
            commands
                .entity(entity)
                .insert(Failed(Failure::from(error.to_string())));
            continue;
        }
        match facts.get::<_, PathSlot>(entity) {
            Some(PathMetadata(None)) => {
                *phase = RunPhase::Missing;
                wake.0.wake_by_ref();
                continue;
            }
            Some(PathMetadata(Some(metadata))) if metadata.is_dir() => {}
            Some(PathMetadata(Some(_))) => {
                commands.entity(entity).insert(Failed(Failure::from(
                    "App bundle target is not a directory",
                )));
                continue;
            }
            None => continue,
        }
        *phase = RunPhase::Verify;
        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn collect_local_entries(
    mut requests: Query<RequestRow<Run, RunPhase>, ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let (entity, request, checkout, settings, mut phase) = (
            row.entity,
            row.request,
            row.checkout,
            row.settings,
            row.phase,
        );
        if !matches!(*phase, RunPhase::Inputs) {
            continue;
        }
        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "local" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        if let Err(error) = ProductMetadata::try_from((&settings.0, &checkout.root)) {
            commands
                .entity(entity)
                .insert(Failed(Failure::from(error.to_string())));
            continue;
        }
        let Some(DirectoryEntries(snapshot)) = facts.get::<_, EntriesSlot>(entity) else {
            continue;
        };
        let mut failed = false;
        for (path, metadata) in snapshot {
            let modified = match metadata.modified() {
                Ok(modified) => modified,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    failed = true;
                    break;
                }
            };
            commands.spawn((
                LocalEntry {
                    path: path.clone(),
                    modified,
                    directory: metadata.is_dir(),
                    symlink: metadata.file_type().is_symlink(),
                },
                ChildOf(entity),
            ));
        }
        if failed {
            continue;
        }
        *phase = RunPhase::Select;
        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests;
