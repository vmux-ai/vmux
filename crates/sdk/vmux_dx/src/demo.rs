use std::path::PathBuf;

use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliInvocation;

pub(crate) mod batch;
pub(crate) mod browser_actions;
pub(crate) mod knowledge_actions;
pub(crate) mod publish;
pub(crate) mod qa;
pub(crate) mod quality;
mod scheduler;
pub(crate) mod session;
pub(crate) mod spec;
pub(crate) mod stage;
pub(crate) mod stale;
pub(crate) mod steps;
pub(crate) mod sync;
pub(crate) mod telemetry;
pub(crate) mod terminal;

pub(crate) struct DemoPlugin;

impl bevy_app::Plugin for DemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(scheduler::DemoSchedulerPlugin);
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

impl DemoOptions {
    pub(crate) fn from_invocation(invocation: &CliInvocation) -> Self {
        let spec = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("spec")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demo-scenarios.ron"));
        let demos_ron = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("demos-ron")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("website/demos.ron"));
        let out_dir = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("out-dir")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp/vmux-demos-out"));
        let only = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("only")
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|slug| !slug.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let jobs = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("jobs")
            .and_then(|raw| raw.parse::<usize>().ok())
            .filter(|count| *count >= 1)
            .unwrap_or(2);
        Self {
            spec,
            demos_ron,
            app_bundle: vmux_ecs::cli::CliInvocationOps(invocation)
                .value("app-bundle")
                .map(PathBuf::from),
            web_dist: vmux_ecs::cli::CliInvocationOps(invocation)
                .value("web-dist")
                .map(PathBuf::from),
            out_dir,
            wallpaper: vmux_ecs::cli::CliInvocationOps(invocation)
                .value("wallpaper")
                .map(PathBuf::from),
            only,
            jobs,
            screenshots: vmux_ecs::cli::CliInvocationOps(invocation).flag("screenshots"),
            validate_only: vmux_ecs::cli::CliInvocationOps(invocation).flag("validate-only"),
            check_stale: vmux_ecs::cli::CliInvocationOps(invocation).flag("check-stale"),
            warn_only: vmux_ecs::cli::CliInvocationOps(invocation).flag("warn-only"),
            only_stale: vmux_ecs::cli::CliInvocationOps(invocation).flag("only-stale"),
            sync_manifest: vmux_ecs::cli::CliInvocationOps(invocation)
                .value("sync-manifest")
                .map(PathBuf::from),
            publish_manifest: vmux_ecs::cli::CliInvocationOps(invocation)
                .value("publish")
                .map(PathBuf::from),
            verify_cdn: vmux_ecs::cli::CliInvocationOps(invocation).flag("verify-cdn"),
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct DemoRecordStep(pub DemoOptions);
