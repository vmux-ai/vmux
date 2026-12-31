use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation};

pub use crate::demo::storage::publish::DemoEnvConfig;
use review::{DemoReviewCompleted, DemoReviewOutcome, DemoReviewPack, DemoReviewSpec};

pub(crate) mod batch;
pub(crate) mod browser_actions;
pub(crate) mod knowledge_actions;
pub(crate) mod publish;
pub(crate) mod qa;
pub(crate) mod quality;
pub mod review;
mod scheduler;
pub(crate) mod session;
pub(crate) mod spec;
pub(crate) mod split;
pub(crate) mod stage;
pub(crate) mod stale;
pub(crate) mod steps;
pub(crate) mod sync;
pub(crate) mod telemetry;
pub(crate) mod terminal;

pub struct DemoPlugin;

impl bevy_app::Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(scheduler::DemoSchedulerPlugin)
            .add_message::<DemoReviewCompleted>()
            .add_systems(Update, execute_review);
    }
}

fn execute_review(
    requests: Query<(Entity, &DemoReviewSpec), Without<DemoReviewOutcome>>,
    mut completed: MessageWriter<DemoReviewCompleted>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let result = DemoReviewPack::try_from(request);
        commands
            .entity(entity)
            .insert(DemoReviewOutcome(result.clone()));
        completed.write(DemoReviewCompleted { entity, result });
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DemoOptions {
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
    pub out_dir: PathBuf,
    pub wallpaper: Option<PathBuf>,
    pub only: Vec<String>,
    pub jobs: usize,
    pub screenshots: bool,
    pub validate_only: bool,
    pub check_stale: bool,
    pub warn_only: bool,
    pub only_stale: bool,
    pub sync_manifest: Option<PathBuf>,
    pub publish_manifest: Option<PathBuf>,
    pub verify_cdn: bool,
}

impl From<&CliInvocation> for DemoOptions {
    fn from(invocation: &CliInvocation) -> Self {
        let value = |id: &str| CliArgValue::from((invocation, id)).0;
        let flag = |id: &str| CliFlag::from((invocation, id)).0;
        let spec = value("spec")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = value("demos-ron")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let out_dir = value("out-dir")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
        let only = value("only")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|slug| !slug.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let jobs = value("jobs")
            .and_then(|raw| raw.parse::<usize>().ok())
            .filter(|count| *count >= 1)
            .unwrap_or(2);
        Self {
            spec,
            demos_ron,
            app_bundle: value("app-bundle").map(PathBuf::from),
            web_dist: value("web-dist").map(PathBuf::from),
            out_dir,
            wallpaper: value("wallpaper").map(PathBuf::from),
            only,
            jobs,
            screenshots: flag("screenshots"),
            validate_only: flag("validate-only"),
            check_stale: flag("check-stale"),
            warn_only: flag("warn-only"),
            only_stale: flag("only-stale"),
            sync_manifest: value("sync-manifest").map(PathBuf::from),
            publish_manifest: value("publish").map(PathBuf::from),
            verify_cdn: flag("verify-cdn"),
        }
    }
}

#[derive(Component, Clone, Debug, FromTemplate)]
pub struct DemoRunSpec {
    pub root_op: Entity,
    pub attempt: u64,
    pub root: PathBuf,
    pub options: DemoOptions,
}

#[derive(Message, Clone, Debug)]
pub struct DemoRunCompleted {
    pub entity: Entity,
    pub context: Entity,
    pub attempt: u64,
    pub result: Result<(), String>,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DemoRunPhase {
    Utility,
    Loading,
    Executing,
    Finalizing,
    Done,
}

#[derive(Component, Clone, Debug, FromTemplate)]
pub(crate) struct DemoRunBound {
    pub root_op: Entity,
    pub attempt: u64,
    pub root: PathBuf,
    pub options: DemoOptions,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoRunCatalog {
    pub(crate) catalog: spec::ScenarioCatalog,
    pub(crate) wallpaper: PathBuf,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum DemoTaskPhase {
    #[default]
    Queued,
    Running,
    Succeeded,
    Failed(String),
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DemoTask {
    pub(crate) slug: String,
    pub(crate) exclusive: bool,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoTaskShot(pub(crate) batch::ScreenshotBatch);

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoTaskVideo(pub(crate) spec::DemoSpec);

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoTaskRecorded(pub(crate) sync::RecordedDemo);
