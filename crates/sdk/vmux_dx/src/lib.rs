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
pub use workspace::Host as DxSelection;

#[cfg(feature = "development")]
use std::env;
use std::error::Error;
#[cfg(feature = "development")]
use std::path::PathBuf;
use std::result;
#[cfg(feature = "development")]
use std::sync::{Arc, Mutex, mpsc};
#[cfg(feature = "development")]
use std::thread;

#[cfg(feature = "development")]
use bevy_app::{App, Update};
#[cfg(feature = "ci-runtime")]
use bevy_ecs::prelude::*;
#[cfg(feature = "development")]
use bevy_ecs::query::{QueryData, QueryFilter};
#[cfg(feature = "development")]
use vmux_ecs::OperationState;
#[cfg(feature = "development")]
use vmux_ecs::cli::{CliArgOsValue, CliInvocation, CliOutcome};
#[cfg(feature = "development")]
use vmux_job::worker::{WorkerPool, WorkerRuntime};
#[cfg(feature = "development")]
use vmux_manifest::manifest as manifest_runtime;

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
mod cargo;
#[cfg(feature = "ci-runtime")]
pub mod ci;
#[cfg(feature = "development")]
mod consumer;
#[cfg(feature = "ci-runtime")]
pub mod consumer_graph;
#[cfg(feature = "development")]
pub mod debug;
#[cfg(feature = "demo")]
pub mod demo;
#[cfg(feature = "development")]
pub mod demo_cli;
#[cfg(feature = "development")]
pub mod doctor;
#[cfg(feature = "ci-runtime")]
pub mod environment;
#[cfg(feature = "development")]
mod example;
#[cfg(feature = "ci-runtime")]
pub mod execution;
#[cfg(feature = "development")]
pub mod frontend;
#[cfg(feature = "development")]
mod frontend_init;
#[cfg(feature = "ci-runtime")]
pub mod fs_jobs;
#[cfg(feature = "development")]
pub mod host_steps;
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
pub mod native;
#[cfg(feature = "development")]
pub mod new;
#[cfg(feature = "package")]
pub mod package;
#[cfg(feature = "ci-runtime")]
pub mod platform;
#[cfg(feature = "development")]
pub mod policy;
#[cfg(feature = "development")]
pub mod process_observation;
#[cfg(feature = "development")]
pub mod product;
#[cfg(feature = "ci-runtime")]
pub mod project_config;
#[cfg(feature = "development")]
pub mod project_kind;
pub mod publish_audit;
#[cfg(feature = "development")]
pub mod repository;
#[cfg(feature = "development")]
mod repository_selection;
#[cfg(feature = "development")]
pub mod reset;
#[cfg(feature = "development")]
mod routing;
#[cfg(feature = "development")]
pub mod scaffold;
#[cfg(feature = "development")]
mod scaffold_react_vite;
#[cfg(feature = "development")]
mod serve;
#[cfg(feature = "development")]
mod setup;
#[cfg(feature = "ci-runtime")]
pub mod signals;
#[cfg(feature = "development")]
mod source;
#[cfg(feature = "development")]
pub mod steps;
#[cfg(feature = "development")]
pub mod storage;
#[cfg(feature = "development")]
pub mod storage_runtime;
#[cfg(feature = "development")]
pub mod tailwind;
#[cfg(feature = "development")]
pub mod target_lock;
#[cfg(feature = "ci-runtime")]
pub mod temporary;
#[cfg(all(test, feature = "ci-runtime"))]
mod testing;
#[cfg(test)]
#[cfg(feature = "development")]
mod tests;
#[cfg(feature = "development")]
pub mod tooling;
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
mod tui_theme;
#[cfg(feature = "typegen")]
pub mod typegen;
#[cfg(feature = "development")]
mod workflow;
#[cfg(feature = "development")]
mod workflow_plan;
#[cfg(feature = "development")]
mod workspace;
#[cfg(feature = "development")]
pub mod wt;

pub type Result<T> = result::Result<T, Box<dyn Error + Send + Sync>>;

#[cfg(feature = "development")]
pub struct DxPlugin;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
#[cfg(feature = "development")]
pub enum Stage {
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
pub enum ExecutionSet {
    Dispatch,
    RunNative,
    Finish,
}

#[cfg(feature = "development")]
impl bevy_app::Plugin for DxPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<WorkerRuntime>() {
            app.insert_resource(WorkerRuntime::from((
                WorkerPool::from(("vmux-dx-short", 1, 16)),
                WorkerPool::from(("vmux-dx-long", 0, 0)),
                WorkerPool::from(("vmux-dx-process", 1, 16)),
            )));
        }
        app.init_resource::<environment::ProcessEnvironment>()
            .add_plugins((
                (
                    manifest_runtime::ManifestPlugin::new(Feature::MANIFEST),
                    workspace::WorkspacePlugin,
                    repository_selection::RepositorySelectionPlugin,
                    debug::DebugPlugin,
                    storage_runtime::StorageRuntimePlugin,
                    process_observation::ProcessObservationPlugin,
                    reset::ResetPlugin,
                    tooling::ToolingPlugin,
                    tui::TuiPlugin,
                ),
                demo_cli::DemoCliPlugin,
                doctor::DoctorPlugin,
                wt::WorktreePlugin,
                new::ScaffoldPlugin,
                intake::IntakePlugin,
                routing::RoutingPlugin,
                workflow::WorkflowPlugin,
                launch::LaunchPlugin,
                host_steps::HostStepsPlugin,
                setup::SetupPlugin,
                lifecycle::LifecyclePlugin,
            ))
            .add_systems(Update, generate_ts_codegen.before(Stage::Initialize))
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
            .add_message::<Completion>();
        if app
            .world_mut()
            .query_filtered::<Entity, With<Mailbox>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Development mailbox"), Mailbox::default()));
        }
    }
}

#[cfg(feature = "development")]
#[vmux_manifest::manifest("vmux.ron")]
pub(crate) struct Feature;

#[derive(Component)]
#[require(Tail)]
#[cfg(feature = "development")]
pub struct Accepted;

#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Admitting;
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Admission;
#[derive(Component)]
#[cfg(feature = "development")]
pub(crate) struct Validated(pub(crate) PathBuf);
#[derive(Component)]
#[component(immutable)]
#[cfg(feature = "development")]
pub struct Started {
    pub context: Entity,
    pub attempt: u64,
}
#[derive(Component)]
#[cfg(feature = "development")]
pub struct Retirement(pub Failure);
#[derive(Component)]
#[cfg(feature = "development")]
pub struct Assigned;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(feature = "development")]
pub struct PendingDrain {
    pub context: Entity,
}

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
pub struct Settings(pub Environment);

#[derive(QueryData)]
#[cfg(feature = "development")]
pub struct CheckoutSettings {
    pub checkout: &'static Checkout,
    pub settings: &'static Settings,
}

#[derive(Component)]
#[cfg(feature = "development")]
pub struct Lease(pub Arc<TargetLock>);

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
pub struct Running;

#[derive(Component)]
#[cfg(feature = "development")]
pub struct Completed;

#[derive(Component)]
#[cfg(feature = "development")]
pub struct Artifact(pub PathBuf);

#[derive(Component)]
#[cfg(feature = "development")]
pub struct Attempt(pub u64);

#[derive(Component)]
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
impl Default for Mailbox {
    fn default() -> Self {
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
pub struct Completion {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub result: result::Result<(), Failure>,
}

#[derive(QueryData)]
#[cfg(feature = "development")]
pub(crate) struct IncomingRow {
    pub(crate) entity: Entity,
    pub(crate) invocation: &'static CliInvocation,
    pub(crate) dispatch: Option<&'static workspace::Dispatch>,
    pub(crate) checkout: Option<&'static Checkout>,
}

#[derive(QueryFilter)]
#[cfg(feature = "development")]
pub(crate) struct IncomingFilter {
    _accepted: Without<Accepted>,
    _outcome: Without<CliOutcome>,
    _waiting: Without<tooling::Waiting>,
    _admitting: Without<Admitting>,
    _preparing: Without<intake::Preparing>,
    _probe: Without<doctor::DoctorProbeSnapshot>,
    _standalone: Without<doctor::StandaloneDoctor>,
}

#[derive(QueryData)]
#[cfg(feature = "development")]
pub(crate) struct InputRow {
    pub(crate) checkout: &'static Checkout,
    pub(crate) settings: &'static Settings,
    pub(crate) storage: &'static Storage,
    pub(crate) lease: Option<&'static Lease>,
    pub(crate) executable: Option<&'static workspace::Executable>,
    pub(crate) state: &'static OperationState,
}

#[cfg(feature = "development")]
fn generate_ts_codegen(
    requests: Query<(Entity, &CliInvocation), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if invocation.command != "dx.checks.codegen" {
            continue;
        }
        let root = CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(env::current_dir, Ok);
        let result = match root {
            Ok(root) => <()>::try_from(&ts_codegen::TsCodegenPlan::from((
                invocation,
                root.as_path(),
            ))),
            Err(error) => Err(error.into()),
        };
        let outcome = match result {
            Ok(()) => Ok(0),
            Err(error) => Err(error.to_string()),
        };
        commands.entity(entity).insert(CliOutcome(outcome));
    }
}
