use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake,
    Lane,
};

use crate::demo::run::DemoOptions;
use crate::demo::run::spec::{DemoSpec, ScenarioCatalog, ScreenshotSpec};
use crate::demo::run::stage::ResolvedDemoPath;
use crate::demo::run::stale::{DemoScenarioHash, StaleAuditor};
use crate::demo::run::sync::{ManifestSummary, RecordedDemo};

use super::media::DemoWallpaperLookup;
use super::publish::{DemoEnvConfig, ProcessDemoEnv};
use super::runner::{BundleStager, DemoRunner, RawDemoCapture, WatchHasher};
use super::screenshots::ScreenshotRunner;

pub(crate) struct DemoJobsPlugin;

impl Plugin for DemoJobsPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<DemoEnvConfig>() {
            app.insert_resource(DemoEnvConfig::from(ProcessDemoEnv));
        }
        app.add_plugins((
            BlockingTaskPlugin::<DemoUtilityOutcome>::default(),
            BlockingTaskPlugin::<DemoLoadOutcome>::default(),
            BlockingTaskPlugin::<DemoCaptureShotOutcome>::default(),
            BlockingTaskPlugin::<DemoRecordVideoOutcome>::default(),
            BlockingTaskPlugin::<DemoFinalizeManifestOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_utility,
                submit_load,
                submit_capture_shot,
                submit_record_video,
                submit_finalize_manifest,
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingDemoUtility {
    pub root: PathBuf,
    pub options: DemoOptions,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoUtilityOutcome(pub(crate) std::result::Result<(), String>);

#[derive(Clone, Debug)]
pub(crate) struct DemoLoadedCatalog {
    pub catalog: ScenarioCatalog,
    pub out_dir: PathBuf,
    pub wallpaper: PathBuf,
    pub stale_slugs: Vec<String>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingDemoLoad {
    pub root: PathBuf,
    pub spec: PathBuf,
    pub demos_ron: PathBuf,
    pub out_dir: PathBuf,
    pub wallpaper: Option<PathBuf>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoLoadOutcome(pub(crate) std::result::Result<DemoLoadedCatalog, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingDemoCaptureShot {
    pub batch_id: String,
    pub shots: Vec<ScreenshotSpec>,
    pub catalog: ScenarioCatalog,
    pub root: PathBuf,
    pub wallpaper: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoCaptureShotOutcome(pub(crate) std::result::Result<String, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingDemoRecordVideo {
    pub demo: DemoSpec,
    pub catalog: ScenarioCatalog,
    pub root: PathBuf,
    pub wallpaper: PathBuf,
    pub out_dir: PathBuf,
    pub app_bundle: Option<PathBuf>,
    pub web_dist: Option<PathBuf>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoRecordVideoOutcome(pub(crate) std::result::Result<RecordedDemo, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingDemoFinalizeManifest {
    pub out_dir: PathBuf,
    pub recorded: Vec<RecordedDemo>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct DemoFinalizeManifestOutcome(pub(crate) std::result::Result<(), String>);

fn submit_utility(
    pending: Query<
        (Entity, &PendingDemoUtility, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DemoUtilityOutcome>>,
        ),
    >,
    env_config: Res<DemoEnvConfig>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        let env_config = env_config.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = DemoRunner(job.root)
                    .execute_utility(&job.options, &env_config)
                    .map_err(|e| e.to_string());
                DemoUtilityOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingDemoUtility>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_load(
    pending: Query<
        (Entity, &PendingDemoLoad, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DemoLoadOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = (|| -> std::result::Result<DemoLoadedCatalog, String> {
                    let spec_path = PathBuf::from(ResolvedDemoPath(&job.root, &job.spec));
                    let demos_ron_path = PathBuf::from(ResolvedDemoPath(&job.root, &job.demos_ron));
                    let catalog = DemoRunner::load_and_validate(&spec_path, &demos_ron_path)
                        .map_err(|e| e.to_string())?;
                    println!(
                        "Validated {} demos & {} screenshots from {}.",
                        catalog.demos.len(),
                        catalog.screenshots.len(),
                        spec_path.display()
                    );
                    let out_dir = PathBuf::from(ResolvedDemoPath(&job.root, &job.out_dir));
                    fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
                    let explicit_wallpaper = job.wallpaper.as_deref().map(|path| {
                        if path == std::path::Path::new("os") {
                            path.to_path_buf()
                        } else {
                            PathBuf::from(ResolvedDemoPath(&job.root, path))
                        }
                    });
                    let default_wallpaper = catalog.defaults.wallpaper.as_deref().map(|path| {
                        PathBuf::from(ResolvedDemoPath(&job.root, std::path::Path::new(path)))
                    });
                    let wallpaper = PathBuf::try_from(DemoWallpaperLookup {
                        store_dir: &out_dir,
                        explicit: explicit_wallpaper.as_deref(),
                        default_wallpaper: default_wallpaper.as_deref(),
                    })
                    .map_err(|e| e.to_string())?;
                    let manifest = if demos_ron_path.is_file() {
                        ManifestSummary::parse_ron(
                            &vmux_path::BoundedFile::read_regular_to_string(
                                &demos_ron_path,
                                4 * 1024 * 1024,
                            )
                            .map_err(|e| e.to_string())?,
                        )
                    } else {
                        ManifestSummary::default()
                    };
                    let mut groups: Vec<(&str, &[String])> =
                        vec![("", catalog.defaults.watch_paths.as_slice())];
                    for demo in &catalog.demos {
                        if !demo.watch_paths.is_empty() {
                            groups.push((demo.slug.as_str(), demo.watch_paths.as_slice()));
                        }
                    }
                    let mut hashes = WatchHasher(job.root.clone())
                        .hash_watch_groups(&groups)
                        .map_err(|e| e.to_string())?;
                    let ui_hash = hashes.remove("").unwrap_or_default();
                    let stale_slugs = StaleAuditor(&catalog)
                        .audit(&ui_hash, &hashes, &manifest)
                        .stale_slugs();
                    Ok(DemoLoadedCatalog {
                        catalog,
                        out_dir,
                        wallpaper,
                        stale_slugs,
                    })
                })();
                DemoLoadOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingDemoLoad>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_capture_shot(
    pending: Query<
        (Entity, &PendingDemoCaptureShot, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DemoCaptureShotOutcome>>,
        ),
    >,
    env_config: Res<DemoEnvConfig>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        let env_config = env_config.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let demo_app = PathBuf::from(format!(
                    "/tmp/Vmux (demo-batch-{}-{}).app",
                    job.batch_id,
                    std::process::id()
                ));
                let result = match BundleStager(job.root.clone()).stage_app_bundle(
                    job.app_bundle.as_deref(),
                    job.web_dist.as_deref(),
                    &demo_app,
                ) {
                    Ok(()) => {
                        let captured = ScreenshotRunner {
                            demo_app: demo_app.clone(),
                            root: job.root.clone(),
                            wallpaper: job.wallpaper.clone(),
                        }
                        .capture_batch(&job.batch_id, &job.shots, &job.catalog, &env_config)
                        .map_err(|e| e.to_string());
                        let _ = fs::remove_dir_all(&demo_app);
                        captured.map(|()| job.batch_id)
                    }
                    Err(error) => Err(error.to_string()),
                };
                DemoCaptureShotOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingDemoCaptureShot>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_record_video(
    pending: Query<
        (Entity, &PendingDemoRecordVideo, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DemoRecordVideoOutcome>>,
        ),
    >,
    env_config: Res<DemoEnvConfig>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        let env_config = env_config.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = (|| -> std::result::Result<RecordedDemo, String> {
                    let raw_dir = job.out_dir.join("raw");
                    fs::create_dir_all(&raw_dir).map_err(|e| e.to_string())?;
                    let demo_app = PathBuf::from(format!(
                        "/tmp/Vmux (demo-vid-{}-{}).app",
                        job.demo.slug,
                        std::process::id()
                    ));
                    BundleStager(job.root.clone())
                        .stage_app_bundle(
                            job.app_bundle.as_deref(),
                            job.web_dist.as_deref(),
                            &demo_app,
                        )
                        .map_err(|e| e.to_string())?;
                    let recorded = (|| -> crate::Result<RecordedDemo> {
                        println!(
                            "=== Recording {} (agent={}) ===",
                            job.demo.slug,
                            job.demo.agent.as_deref().unwrap_or("none")
                        );
                        let raw = RawDemoCapture {
                            demo_app: demo_app.clone(),
                            root: job.root.clone(),
                            wallpaper: job.wallpaper.clone(),
                            raw_dir,
                        }
                        .capture(&job.demo, &job.catalog, &env_config)?;
                        let mut meta = RecordedDemo::try_from((&raw, job.out_dir.as_path()))?;
                        let mut groups: Vec<(&str, &[String])> =
                            vec![("", job.catalog.defaults.watch_paths.as_slice())];
                        if !job.demo.watch_paths.is_empty() {
                            groups.push((job.demo.slug.as_str(), job.demo.watch_paths.as_slice()));
                        }
                        let hashes = WatchHasher(job.root.clone()).hash_watch_groups(&groups)?;
                        let ui_hash = hashes.get("").map(String::as_str).unwrap_or_default();
                        let demo_ui_hash = hashes.get(&job.demo.slug).map(String::as_str);
                        meta.ui_fingerprint = Some(String::from(DemoScenarioHash {
                            demo: &job.demo,
                            base_ui_hash: ui_hash,
                            demo_ui_hash,
                        }));
                        println!(
                            "  -> {} ({:.1}s, fp={}, audit={})",
                            meta.r2_key,
                            meta.duration_sec,
                            meta.ui_fingerprint.as_deref().unwrap_or("-"),
                            meta.audit_path
                        );
                        Ok(meta)
                    })()
                    .map_err(|e| e.to_string());
                    let _ = fs::remove_dir_all(&demo_app);
                    recorded
                })();
                DemoRecordVideoOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingDemoRecordVideo>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_finalize_manifest(
    pending: Query<
        (Entity, &PendingDemoFinalizeManifest, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<DemoFinalizeManifestOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Process, move |_| {
            let result = (|| -> std::result::Result<(), String> {
                let manifest_path = job.out_dir.join("manifest.json");
                let mut merged: BTreeMap<String, RecordedDemo> = BTreeMap::new();
                if manifest_path.is_file()
                    && let Ok(items) = vmux_path::BoundedFile::read_decoded_str(
                        &manifest_path,
                        4 * 1024 * 1024,
                        |text| serde_json::from_str::<Vec<RecordedDemo>>(text),
                    )
                {
                    for item in items {
                        merged.insert(item.slug.clone(), item);
                    }
                }
                for item in job.recorded {
                    merged.insert(item.slug.clone(), item);
                }
                let list: Vec<&RecordedDemo> = merged.values().collect();
                vmux_path::AtomicFile::write_encoded_with_mode(
                    &manifest_path,
                    &list,
                    0o644,
                    serde_json::to_string_pretty,
                )
                .map_err(|e| e.to_string())?;
                for item in &list {
                    if let Some(telemetry) = &item.telemetry {
                        println!("{}", telemetry.summary_line(&item.slug));
                    }
                }
                println!(
                    "Done. Inspect every audit_*.png contact sheet before publishing! Manifest: {}",
                    manifest_path.display()
                );
                Ok(())
            })();
            DemoFinalizeManifestOutcome(result)
        })).0 {
            commands
                .entity(entity)
                .try_remove::<PendingDemoFinalizeManifest>()
                .try_insert(OperationState::Running);
        }
    }
}
