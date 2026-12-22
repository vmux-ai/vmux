use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
pub use publish::Publish;
pub(crate) use queries::Facts;
pub use requests::{
    Acquire, Bundle, Capacity, Clear, Compile, IdentityRequest, Invoke, Run, Sign, Snapshot, Stop,
    Tool,
};
use vmux_ecs::{Operation, Order};
use vmux_job::JobSet;

use crate::execution::Failure;
use jobs::{
    AcquireTarget, CaptureOutput, CleanupQueue, CloneExecutable, CopyFile, CreateDirectory,
    CreateTemporary, HashFile, HashInput, InspectPath, IoJob, LinkPath, ProbeProcess,
    ReadDirectory, ReadFile, RemoveDirectory, RemoveFile, RenamePath, RunProcess, SpawnProcess,
    WriteFile,
};
use requests::Inheritance;
use state::{After, Optional};

mod assembly;
mod candidates;
mod commands;
mod credentials;
mod drain;
mod fingerprint;
pub(crate) mod fs_jobs;
mod io;
pub(crate) mod jobs;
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
        app.init_resource::<CleanupQueue>()
            .init_resource::<Inheritance>()
            .add_message::<crate::tui::Notice>()
            .add_message::<crate::tui::ArtifactObserved>()
            .add_plugins((
                (
                    crate::cargo::CargoPlugin,
                    crate::compiler_lint::CompilerLintPlugin,
                    publish::PublishPlugin,
                    readiness::ReadinessPlugin,
                    io::IoPlugin::<CaptureOutput>::default(),
                    io::IoPlugin::<ProbeProcess>::default(),
                    io::IoPlugin::<HashInput>::default(),
                    io::IoPlugin::<RemoveDirectory>::default(),
                    io::IoPlugin::<CloneExecutable>::default(),
                    io::IoPlugin::<crate::compiler_lint::jobs::Prepare>::default(),
                    io::IoPlugin::<crate::compiler_lint::jobs::Read>::default(),
                    io::IoPlugin::<SpawnProcess>::default(),
                    io::IoPlugin::<RunProcess>::default(),
                    io::IoPlugin::<ReadFile>::default(),
                ),
                (
                    io::IoPlugin::<HashFile>::default(),
                    io::IoPlugin::<InspectPath>::default(),
                    io::IoPlugin::<ReadDirectory>::default(),
                    io::IoPlugin::<CreateDirectory>::default(),
                    io::IoPlugin::<CopyFile>::default(),
                    io::IoPlugin::<RemoveFile>::default(),
                    io::IoPlugin::<LinkPath>::default(),
                    io::IoPlugin::<WriteFile>::default(),
                    io::IoPlugin::<RenamePath>::default(),
                    io::IoPlugin::<CreateTemporary>::default(),
                    io::IoPlugin::<AcquireTarget>::default(),
                ),
                (
                    lifecycle::LifecyclePlugin,
                    drain::DrainPlugin,
                    credentials::CredentialsPlugin,
                    maintenance::MaintenancePlugin,
                    layout::LayoutPlugin,
                    assembly::AssemblyPlugin,
                    probe::ProbePlugin,
                    candidates::CandidatesPlugin,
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
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Stage {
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
pub(crate) struct Io;

#[derive(Component)]
pub(super) struct Admitted;

#[derive(Component)]
pub(super) struct Queued;

#[derive(Component, Default)]
#[require(crate::Step)]
pub(crate) struct Request;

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
pub struct Lease(pub Option<std::sync::Arc<crate::target_lock::TargetLock>>);

#[derive(Component, Clone, Copy)]
pub(crate) struct Root(pub(super) Entity);

#[derive(Component, Clone, Copy)]
pub(super) struct Owner(pub(super) Entity);

#[derive(Component)]
pub(crate) struct Sequence(pub(super) u32);

#[derive(SystemParam)]
pub(crate) struct IoWriter<'w, 's> {
    pub commands: Commands<'w, 's>,
}

impl IoWriter<'_, '_> {
    pub fn request<J: IoJob, R: bevy_ecs::bundle::Bundle>(
        &mut self,
        sequence: &mut Sequence,
        owner: Entity,
        previous: &mut Option<Entity>,
        job: J,
        role: R,
        optional: bool,
    ) {
        let mut child = self.commands.spawn((
            Operation::bundle("dx.debug.io").unwrap(),
            Io,
            job,
            role,
            Order(sequence.0),
            ChildOf(owner),
        ));
        sequence.0 += 1;
        if let Some(previous) = *previous {
            child.insert(After(previous));
        }
        if optional {
            child.insert(Optional);
        }
        *previous = Some(child.id());
    }
}

#[derive(Component)]
pub(crate) struct Complete;

#[derive(Component, Clone)]
pub(crate) struct Failed(pub Failure);

#[cfg(test)]
mod tests;
