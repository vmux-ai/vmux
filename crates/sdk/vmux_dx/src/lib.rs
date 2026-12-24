#[cfg(feature = "ci-runtime")]
pub use ci::{CiPlugin, CiRun};
#[cfg(feature = "development")]
pub use manifest::ManifestPlugin;
#[cfg(feature = "ci-runtime")]
pub use project_config::{
    BeforeBundleHook, DxConfiguredProject, DxProjectConfig, PackagingContext, PackagingHookOutcome,
    VerifyBundleHook,
};
#[cfg(feature = "ci-runtime")]
pub use vmux_job::JobsPlugin;

#[cfg(feature = "development")]
use std::ffi::OsString;
#[cfg(feature = "development")]
use std::sync::{Arc, Mutex, mpsc};
#[cfg(feature = "development")]
use std::thread;

#[cfg(feature = "development")]
use bevy_app::{App, Update};
#[cfg(feature = "ci-runtime")]
use bevy_ecs::prelude::*;
#[cfg(feature = "development")]
use vmux_ecs::OperationState;
#[cfg(feature = "development")]
use vmux_ecs::cli::{CliInvocation, CliResult};
#[cfg(feature = "development")]
use vmux_feature::manifest::FeaturePlugin;

#[cfg(feature = "ci-runtime")]
use environment::Environment;
#[cfg(feature = "development")]
use execution::Failure;
#[cfg(feature = "development")]
use repository::Checkout;
#[cfg(feature = "development")]
use steps::{ConfiguredToolPath, ProducedArtifacts};
#[cfg(feature = "development")]
use storage::Storage;
#[cfg(feature = "development")]
use target_lock::TargetLock;

#[cfg(feature = "development")]
pub mod architecture;
#[cfg(feature = "development")]
mod bundle;
#[cfg(feature = "development")]
mod cargo;
#[cfg(feature = "development")]
pub mod check;
#[cfg(feature = "ci-runtime")]
mod ci;
#[cfg(feature = "ci-syntax")]
#[cfg(feature = "development")]
mod ci_changes;
#[cfg(feature = "development")]
mod ci_scope;
#[cfg(feature = "development")]
mod cli_package;
#[cfg(feature = "development")]
mod compiler_lint;
#[cfg(feature = "development")]
mod consumer;
#[cfg(feature = "ci-runtime")]
mod consumer_graph;
#[cfg(feature = "development")]
mod debug;
#[cfg(feature = "development")]
mod demo;
#[cfg(feature = "development")]
pub mod demo_cli;
#[cfg(feature = "ci-runtime")]
mod environment;
#[cfg(feature = "development")]
mod example;
#[cfg(feature = "ci-runtime")]
mod execution;
#[cfg(feature = "development")]
mod frontend;
#[cfg(feature = "development")]
mod frontend_init;
#[cfg(feature = "ci-runtime")]
mod fs_jobs;
#[cfg(feature = "development")]
mod host_steps;
#[cfg(feature = "development")]
mod intake;
#[cfg(feature = "development")]
mod launch;
#[cfg(feature = "development")]
mod lifecycle;
#[cfg(feature = "development")]
mod local;
#[cfg(feature = "development")]
mod manifest;
#[cfg(feature = "development")]
mod native;
#[cfg(feature = "development")]
pub mod new;
#[cfg(feature = "development")]
mod package;
#[cfg(feature = "ci-runtime")]
mod platform;
#[cfg(feature = "development")]
mod policy;
#[cfg(feature = "development")]
mod process_observation;
#[cfg(feature = "development")]
mod product;
#[cfg(feature = "ci-runtime")]
pub mod project_config;
#[cfg(feature = "development")]
mod project_kind;
#[cfg(feature = "development")]
mod publication;
pub mod publish_audit;
#[cfg(feature = "development")]
pub mod repository;
#[cfg(feature = "development")]
mod repository_selection;
#[cfg(feature = "development")]
mod reset;
#[cfg(feature = "development")]
mod routing;
#[cfg(feature = "development")]
mod scaffold;
#[cfg(feature = "development")]
mod scaffold_react_vite;
#[cfg(feature = "development")]
mod serve;
#[cfg(feature = "development")]
mod setup;
#[cfg(feature = "ci-runtime")]
mod signals;
#[cfg(feature = "development")]
mod source;
#[cfg(feature = "development")]
mod steps;
#[cfg(feature = "development")]
mod storage;
#[cfg(feature = "development")]
mod storage_runtime;
#[cfg(feature = "development")]
mod tailwind;
#[cfg(feature = "development")]
mod target_lock;
#[cfg(feature = "ci-runtime")]
mod temporary;
#[cfg(all(test, feature = "ci-runtime"))]
mod testing;
#[cfg(test)]
#[cfg(feature = "development")]
mod tests;
#[cfg(feature = "development")]
mod tooling;
#[cfg(feature = "development")]
pub mod ts_codegen;
#[cfg(feature = "development")]
mod ts_codegen_rust;
#[cfg(feature = "development")]
mod ts_codegen_types;
#[cfg(feature = "development")]
mod tui;
#[cfg(feature = "development")]
mod tui_render;
#[cfg(feature = "development")]
pub mod updates;
#[cfg(feature = "development")]
pub mod version_bump;
#[cfg(feature = "development")]
mod workflow;
#[cfg(feature = "development")]
mod workflow_plan;
#[cfg(feature = "development")]
mod workspace;
#[cfg(feature = "development")]
pub mod wt;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[cfg(feature = "development")]
pub struct DxPlugin;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(feature = "development")]
pub(crate) enum Stage {
    Initialize,
    Execute,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(feature = "development")]
pub(crate) enum ExecuteStep {
    Prepare,
    Plan,
    Lifecycle,
    Start,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(feature = "development")]
pub(crate) enum ExecutionSet {
    Dispatch,
    RunNative,
    Finish,
}

#[cfg(feature = "development")]
impl bevy_app::Plugin for DxPlugin {
    fn build(&self, app: &mut App) {
        if !app
            .world()
            .contains_resource::<vmux_job::blocking::BlockingRuntime>()
        {
            app.insert_resource(vmux_job::blocking::BlockingRuntime::new(
                vmux_job::blocking::BlockingPool::new("vmux-dx-short", 1, 16),
                vmux_job::blocking::BlockingPool::new("vmux-dx-long", 0, 0),
                vmux_job::blocking::BlockingPool::new("vmux-dx-process", 1, 16),
            ));
        }
        app.add_plugins((
            (
                FeaturePlugin::<Feature>::default(),
                CiPlugin,
                updates::UpdatesPlugin,
                workspace::WorkspacePlugin,
                repository_selection::RepositorySelectionPlugin,
                debug::DebugPlugin,
                storage_runtime::StorageRuntimePlugin,
                process_observation::ProcessObservationPlugin,
                publication::PublicationPlugin,
                cli_package::CliPackagePlugin,
                package::PackagePlugin,
                reset::ResetPlugin,
                tooling::ToolingPlugin,
                tui::TuiPlugin,
            ),
            version_bump::VersionBumpPlugin,
            ts_codegen::TsCodegenPlugin,
            check::CheckPlugin,
            demo_cli::DemoCliPlugin,
            wt::WorktreePlugin,
            new::ScaffoldPlugin,
            intake::IntakePlugin,
            routing::RoutingPlugin,
            workflow::WorkflowPlugin,
            launch::LaunchPlugin,
            host_steps::HostStepsPlugin,
            setup::SetupPlugin,
            demo::DemoPlugin,
            lifecycle::LifecyclePlugin,
        ))
        .configure_sets(
            Update,
            (
                Stage::Initialize,
                repository_selection::Stage::Resolve,
                Stage::Execute,
            )
                .chain(),
        )
        .configure_sets(
            Update,
            (
                ExecutionSet::Dispatch,
                ExecutionSet::RunNative,
                ExecutionSet::Finish,
            )
                .chain()
                .in_set(Stage::Execute),
        )
        .configure_sets(
            Update,
            (
                ExecuteStep::Prepare,
                ExecuteStep::Plan,
                ExecuteStep::Lifecycle,
                ExecuteStep::Start,
            )
                .chain()
                .before(ExecutionSet::Dispatch)
                .in_set(Stage::Execute),
        )
        .insert_resource(Mailbox::new())
        .add_message::<Completion>();
    }
}

#[cfg(feature = "development")]
impl DxPlugin {
    pub fn selected(arguments: impl Iterator<Item = OsString>) -> bool {
        workspace::Host::selected(arguments.collect())
    }
}

#[cfg(feature = "development")]
#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;

#[derive(Component)]
#[require(Tail)]
#[cfg(feature = "development")]
pub(crate) struct Accepted;

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Admitting;
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Admission;
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Validated(pub(crate) std::path::PathBuf);
#[derive(Component)]
#[component(immutable)]
#[cfg(feature = "development")]
pub(crate) struct Started {
    pub(crate) context: Entity,
    pub(crate) attempt: u64,
}
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Retirement(pub(crate) Failure);
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Assigned;

#[derive(Component, Default)]
#[cfg(feature = "development")]
pub(crate) struct Tail(pub(crate) Option<Entity>);

#[cfg(feature = "development")]
#[derive(Component, Default)]
pub(crate) struct Step;

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct NativeSubmitted;

#[derive(Component, Clone)]
#[cfg(feature = "ci-runtime")]
pub(crate) struct Settings(pub(crate) Environment);

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Lease(pub(crate) Arc<TargetLock>);

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Predecessor(pub(crate) Entity);

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Predecessors(pub(crate) Vec<Entity>);

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Parallel;

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Running;

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Completed;

#[derive(Component)]
#[cfg(feature = "development")]
pub struct Artifact(pub std::path::PathBuf);

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Attempt(pub(crate) u64);

#[derive(Resource)]
#[cfg(feature = "development")]
pub(crate) struct Mailbox {
    pub(crate) sender: mpsc::SyncSender<Completion>,
    pub(crate) receiver: Mutex<mpsc::Receiver<Completion>>,
    pub(crate) tool_path_tx: mpsc::SyncSender<(Entity, ConfiguredToolPath)>,
    pub(crate) tool_path_rx: Mutex<mpsc::Receiver<(Entity, ConfiguredToolPath)>>,
    pub(crate) artifacts_tx: mpsc::SyncSender<(Entity, ProducedArtifacts)>,
    pub(crate) artifacts_rx: Mutex<mpsc::Receiver<(Entity, ProducedArtifacts)>>,
    pub(crate) wake: thread::Thread,
}

#[cfg(feature = "development")]
impl Mailbox {
    fn new() -> Self {
        let (sender, receiver) = mpsc::sync_channel(1);
        let (tool_path_tx, tool_path_rx) = mpsc::sync_channel(1);
        let (artifacts_tx, artifacts_rx) = mpsc::sync_channel(1);
        Self {
            sender,
            receiver: Mutex::new(receiver),
            tool_path_tx,
            tool_path_rx: Mutex::new(tool_path_rx),
            artifacts_tx,
            artifacts_rx: Mutex::new(artifacts_rx),
            wake: thread::current(),
        }
    }
}

#[derive(Message)]
#[cfg(feature = "development")]
pub(crate) struct Completion {
    pub(crate) entity: Entity,
    pub(crate) context: Entity,
    pub(crate) attempt: u64,
    pub(crate) result: std::result::Result<(), Failure>,
}

#[cfg(feature = "development")]
pub(crate) type Completions<'w, 's> = Query<
    'w,
    's,
    (
        Option<&'static ChildOf>,
        Option<&'static Attempt>,
        &'static Started,
    ),
    (With<Running>, With<Step>, Without<Admission>),
>;

#[cfg(feature = "development")]
pub(crate) type Incoming<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        Option<&'static workspace::Dispatch>,
        Option<&'static Checkout>,
    ),
    (
        Without<Accepted>,
        Without<CliResult>,
        Without<tooling::Waiting>,
        Without<Admitting>,
        Without<intake::Preparing>,
    ),
>;
#[cfg(feature = "development")]
pub(crate) type Pending<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Has<debug::Request>,
        &'static ChildOf,
        Option<&'static Predecessor>,
        Option<&'static Predecessors>,
        Has<Parallel>,
        &'static Attempt,
    ),
    (With<Step>, Without<Running>, Without<Completed>),
>;
#[cfg(feature = "development")]
pub(crate) type Inputs<'w, 's> = Query<
    'w,
    's,
    (
        &'static Checkout,
        &'static Settings,
        &'static Storage,
        Option<&'static Lease>,
        Option<&'static workspace::Executable>,
        &'static OperationState,
    ),
    Without<CliResult>,
>;
#[cfg(feature = "development")]
pub(crate) type Cancellations<'w, 's> =
    Query<'w, 's, (Entity, &'static mut OperationState), (With<Accepted>, Without<CliResult>)>;
#[cfg(feature = "development")]
pub(crate) type Finishing<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Children, &'static OperationState),
    (
        With<Accepted>,
        Without<routing::AutoBuild>,
        Without<CliResult>,
    ),
>;
