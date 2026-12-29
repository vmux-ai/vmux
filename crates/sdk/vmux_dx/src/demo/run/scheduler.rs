use std::collections::BTreeSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
use vmux_ecs::{JobWake, OperationBundle, OperationState};
use vmux_job::BlockingTaskFailed;

use crate::demo::storage::jobs::{
    DemoCaptureShotOutcome, DemoFinalizeManifestOutcome, DemoJobsPlugin, DemoLoadOutcome,
    DemoRecordVideoOutcome, DemoUtilityOutcome, PendingDemoCaptureShot,
    PendingDemoFinalizeManifest, PendingDemoLoad, PendingDemoRecordVideo, PendingDemoUtility,
};

use super::batch::{ScreenshotBatch, ScreenshotBatchInput};
use super::{
    DemoRunBound, DemoRunCatalog, DemoRunCompleted, DemoRunPhase, DemoRunSpec, DemoTask,
    DemoTaskPhase, DemoTaskRecorded, DemoTaskShot, DemoTaskVideo,
};

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
enum DemoPhase {
    Intake,
    CollectLoad,
    CollectTasks,
    Dispatch,
    Finalize,
}

pub(crate) struct DemoSchedulerPlugin;

impl bevy_app::Plugin for DemoSchedulerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DemoRunCompleted>()
            .add_plugins(DemoJobsPlugin)
            .configure_sets(
                Update,
                (
                    DemoPhase::Intake,
                    DemoPhase::CollectLoad,
                    DemoPhase::CollectTasks,
                    DemoPhase::Dispatch,
                    DemoPhase::Finalize,
                )
                    .chain(),
            )
            .add_systems(Update, intake.in_set(DemoPhase::Intake))
            .add_systems(
                Update,
                (collect_utility, collect_load).in_set(DemoPhase::CollectLoad),
            )
            .add_systems(
                Update,
                (collect_shot_tasks, collect_video_tasks, collect_finalize)
                    .in_set(DemoPhase::CollectTasks),
            )
            .add_systems(Update, dispatch.in_set(DemoPhase::Dispatch))
            .add_systems(Update, finalize.in_set(DemoPhase::Finalize));
    }
}

fn intake(
    requests: Query<(Entity, &DemoRunSpec), Without<DemoRunPhase>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some((entity, request)) = requests.iter().next() else {
        return;
    };
    let options = request.options.clone();
    let bound = DemoRunBound {
        root_op: request.root_op,
        attempt: request.attempt,
        root: request.root.clone(),
        options: options.clone(),
    };
    let is_utility = options.validate_only
        || options.check_stale
        || options.verify_cdn
        || options.sync_manifest.is_some()
        || options.publish_manifest.is_some();
    if is_utility {
        commands.entity(entity).remove::<DemoRunSpec>().insert((
            OperationBundle::named("demo.utility"),
            DemoRunPhase::Utility,
            bound,
            PendingDemoUtility {
                root: request.root.clone(),
                options,
            },
        ));
    } else {
        commands.entity(entity).remove::<DemoRunSpec>().insert((
            OperationBundle::named("demo.run"),
            DemoRunPhase::Loading,
            bound,
            PendingDemoLoad {
                root: request.root.clone(),
                spec: options.spec,
                demos_ron: options.demos_ron,
                out_dir: options.out_dir,
                wallpaper: options.wallpaper,
            },
        ));
    }
    if let Some(wake) = wake.as_ref() {
        wake.0.wake_by_ref();
    }
}

impl From<(Entity, &DemoRunBound, Result<(), String>)> for DemoRunCompleted {
    fn from((entity, run, result): (Entity, &DemoRunBound, Result<(), String>)) -> Self {
        Self {
            entity,
            context: run.root_op,
            attempt: run.attempt,
            result,
        }
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct RunOutcome<O: Component> {
    entity: Entity,
    run: &'static mut DemoRunBound,
    phase: &'static mut DemoRunPhase,
    outcome: Option<&'static O>,
    failed: Option<&'static BlockingTaskFailed<O>>,
}

#[derive(QueryData)]
#[query_data(mutable)]
struct TaskOutcome<O: Component> {
    entity: Entity,
    task: &'static DemoTask,
    phase: &'static mut DemoTaskPhase,
    outcome: Option<&'static O>,
    failed: Option<&'static BlockingTaskFailed<O>>,
}

#[derive(QueryFilter)]
struct BlockingOutcomeFilter<O: Component> {
    _ready: Or<(With<O>, With<BlockingTaskFailed<O>>)>,
}

fn collect_utility(
    mut runs: Query<RunOutcome<DemoUtilityOutcome>, BlockingOutcomeFilter<DemoUtilityOutcome>>,
    mut completed: MessageWriter<DemoRunCompleted>,
    mut commands: Commands,
) {
    for mut item in &mut runs {
        commands
            .entity(item.entity)
            .remove::<(DemoUtilityOutcome, BlockingTaskFailed<DemoUtilityOutcome>)>();
        *item.phase = DemoRunPhase::Done;
        let result = match (item.outcome, item.failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let state = result
            .as_ref()
            .map_or(OperationState::Failed, |_| OperationState::Succeeded);
        commands.entity(item.entity).insert(state);
        completed.write(DemoRunCompleted::from((item.entity, &*item.run, result)));
    }
}

fn collect_load(
    mut runs: Query<RunOutcome<DemoLoadOutcome>, BlockingOutcomeFilter<DemoLoadOutcome>>,
    mut completed: MessageWriter<DemoRunCompleted>,
    mut commands: Commands,
) {
    for mut item in &mut runs {
        let run_entity = item.entity;
        commands
            .entity(run_entity)
            .remove::<(DemoLoadOutcome, BlockingTaskFailed<DemoLoadOutcome>)>();
        let result = match (item.outcome, item.failed) {
            (Some(DemoLoadOutcome(res)), _) => res.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let loaded = match result {
            Ok(loaded) => loaded,
            Err(error) => {
                *item.phase = DemoRunPhase::Done;
                commands.entity(run_entity).insert(OperationState::Failed);
                completed.write(DemoRunCompleted::from((run_entity, &*item.run, Err(error))));
                continue;
            }
        };
        let selected: BTreeSet<&str> = item.run.options.only.iter().map(String::as_str).collect();
        let stale_set: BTreeSet<&str> = loaded.stale_slugs.iter().map(String::as_str).collect();
        let wanted = |slug: &str| {
            (selected.is_empty() || selected.contains(slug))
                && (!item.run.options.only_stale || stale_set.contains(slug))
        };
        if item.run.options.screenshots {
            let selected_shots: Vec<_> = loaded
                .catalog
                .screenshots
                .iter()
                .filter(|s| wanted(&s.slug))
                .cloned()
                .collect();
            let batches = Vec::<ScreenshotBatch>::from(ScreenshotBatchInput(&selected_shots));
            commands.entity(run_entity).insert((
                DemoRunCatalog {
                    catalog: loaded.catalog,
                    wallpaper: loaded.wallpaper,
                },
                Children::spawn(SpawnIter(batches.into_iter().map(|batch| {
                    (
                        OperationBundle::named("demo.shot").retained(),
                        Name::new(format!("demo-batch-{}", batch.id)),
                        DemoTask {
                            slug: batch.id.clone(),
                            exclusive: batch.exclusive,
                        },
                        DemoTaskPhase::Queued,
                        DemoTaskShot(batch),
                    )
                }))),
            ));
        } else {
            let demos: Vec<_> = loaded
                .catalog
                .demos
                .iter()
                .filter(|d| wanted(&d.slug))
                .cloned()
                .collect();
            commands.entity(run_entity).insert((
                DemoRunCatalog {
                    catalog: loaded.catalog,
                    wallpaper: loaded.wallpaper,
                },
                Children::spawn(SpawnIter(demos.into_iter().map(|demo| {
                    (
                        OperationBundle::named("demo.video").retained(),
                        Name::new(format!("demo-video-{}", demo.slug)),
                        DemoTask {
                            slug: demo.slug.clone(),
                            exclusive: demo.boot_vm,
                        },
                        DemoTaskPhase::Queued,
                        DemoTaskVideo(demo),
                    )
                }))),
            ));
        }
        item.run.options.out_dir = loaded.out_dir;
        *item.phase = DemoRunPhase::Executing;
    }
}

fn collect_shot_tasks(
    mut tasks: Query<
        TaskOutcome<DemoCaptureShotOutcome>,
        BlockingOutcomeFilter<DemoCaptureShotOutcome>,
    >,
    mut commands: Commands,
) {
    for mut item in &mut tasks {
        commands.entity(item.entity).remove::<(
            DemoCaptureShotOutcome,
            BlockingTaskFailed<DemoCaptureShotOutcome>,
        )>();
        *item.phase = match (item.outcome, item.failed) {
            (Some(DemoCaptureShotOutcome(Ok(_))), _) => {
                commands
                    .entity(item.entity)
                    .insert(OperationState::Succeeded);
                DemoTaskPhase::Succeeded
            }
            (Some(DemoCaptureShotOutcome(Err(error))), _) => {
                commands.entity(item.entity).insert(OperationState::Failed);
                DemoTaskPhase::Failed(format!("[{}] {error}", item.task.slug))
            }
            (None, Some(failed)) => {
                commands.entity(item.entity).insert(OperationState::Failed);
                DemoTaskPhase::Failed(format!("[{}] {}", item.task.slug, failed.error))
            }
            (None, None) => continue,
        };
    }
}

fn collect_video_tasks(
    mut tasks: Query<
        TaskOutcome<DemoRecordVideoOutcome>,
        BlockingOutcomeFilter<DemoRecordVideoOutcome>,
    >,
    mut commands: Commands,
) {
    for mut item in &mut tasks {
        commands.entity(item.entity).remove::<(
            DemoRecordVideoOutcome,
            BlockingTaskFailed<DemoRecordVideoOutcome>,
        )>();
        match (item.outcome, item.failed) {
            (Some(DemoRecordVideoOutcome(Ok(recorded))), _) => {
                *item.phase = DemoTaskPhase::Succeeded;
                commands.entity(item.entity).insert((
                    OperationState::Succeeded,
                    DemoTaskRecorded(recorded.clone()),
                ));
            }
            (Some(DemoRecordVideoOutcome(Err(error))), _) => {
                commands.entity(item.entity).insert(OperationState::Failed);
                *item.phase = DemoTaskPhase::Failed(format!("[{}] {error}", item.task.slug));
            }
            (None, Some(failed)) => {
                commands.entity(item.entity).insert(OperationState::Failed);
                *item.phase =
                    DemoTaskPhase::Failed(format!("[{}] {}", item.task.slug, failed.error));
            }
            (None, None) => {}
        }
    }
}

fn dispatch(
    runs: Query<(Entity, &DemoRunBound, &DemoRunPhase, &DemoRunCatalog)>,
    root_states: Query<&OperationState>,
    mut tasks: Query<(
        Entity,
        &ChildOf,
        &DemoTask,
        &mut DemoTaskPhase,
        Option<&DemoTaskShot>,
        Option<&DemoTaskVideo>,
    )>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (run_entity, run, run_phase, catalog_res) in &runs {
        if *run_phase != DemoRunPhase::Executing {
            continue;
        }
        if root_states
            .get(run.root_op)
            .is_ok_and(|s| matches!(s, OperationState::Canceled))
        {
            for (e, parent, _, phase, _, _) in &tasks {
                if parent.parent() == run_entity && *phase == DemoTaskPhase::Running {
                    commands.entity(e).insert(OperationState::Canceled);
                }
            }
            continue;
        }
        let (mut running, mut exclusive_running, mut has_failed) = (0usize, false, false);
        for (_, parent, task, phase, _, _) in &tasks {
            if parent.parent() != run_entity {
                continue;
            }
            match *phase {
                DemoTaskPhase::Running => {
                    running += 1;
                    exclusive_running |= task.exclusive;
                }
                DemoTaskPhase::Failed(_) => has_failed = true,
                DemoTaskPhase::Queued | DemoTaskPhase::Succeeded => {}
            }
        }
        if exclusive_running || has_failed {
            continue;
        }
        let limit = run.options.jobs.max(1);
        for (task_entity, parent, task, mut phase, shot, video) in &mut tasks {
            if parent.parent() != run_entity || *phase != DemoTaskPhase::Queued {
                continue;
            }
            if task.exclusive && running > 0 {
                continue;
            }
            if !task.exclusive && running >= limit {
                break;
            }
            running += 1;
            exclusive_running = task.exclusive;
            *phase = DemoTaskPhase::Running;
            if let Some(batch) = shot {
                commands.entity(task_entity).insert((
                    OperationState::Running,
                    PendingDemoCaptureShot {
                        batch_id: batch.0.id.clone(),
                        shots: batch.0.shots.clone(),
                        catalog: catalog_res.catalog.clone(),
                        root: run.root.clone(),
                        wallpaper: catalog_res.wallpaper.clone(),
                        app_bundle: run.options.app_bundle.clone(),
                        web_dist: run.options.web_dist.clone(),
                    },
                ));
            } else if let Some(video) = video {
                commands.entity(task_entity).insert((
                    OperationState::Running,
                    PendingDemoRecordVideo {
                        demo: video.0.clone(),
                        catalog: catalog_res.catalog.clone(),
                        root: run.root.clone(),
                        wallpaper: catalog_res.wallpaper.clone(),
                        out_dir: run.options.out_dir.clone(),
                        app_bundle: run.options.app_bundle.clone(),
                        web_dist: run.options.web_dist.clone(),
                    },
                ));
            }
            if let Some(wake) = wake.as_ref() {
                wake.0.wake_by_ref();
            }
            if exclusive_running {
                break;
            }
        }
    }
}

fn finalize(
    mut runs: Query<(Entity, &DemoRunBound, &mut DemoRunPhase)>,
    root_states: Query<&OperationState>,
    tasks: Query<(Entity, &ChildOf, &DemoTaskPhase, Option<&DemoTaskRecorded>)>,
    wake: Option<Res<JobWake>>,
    mut completed: MessageWriter<DemoRunCompleted>,
    mut commands: Commands,
) {
    for (run_entity, run, mut run_phase) in &mut runs {
        if *run_phase != DemoRunPhase::Executing {
            continue;
        }
        let canceled = root_states
            .get(run.root_op)
            .is_ok_and(|s| matches!(s, OperationState::Canceled));
        let (mut active, mut still_running) = (false, false);
        let mut first_error = canceled.then(|| "canceled".to_string());
        let (mut recorded, mut child_entities) = (Vec::new(), Vec::new());
        for (task_entity, parent, phase, meta) in &tasks {
            if parent.parent() != run_entity {
                continue;
            }
            child_entities.push(task_entity);
            match phase {
                DemoTaskPhase::Queued => active = true,
                DemoTaskPhase::Running => {
                    active = true;
                    still_running = true;
                }
                DemoTaskPhase::Succeeded => recorded.extend(meta.map(|m| m.0.clone())),
                DemoTaskPhase::Failed(err) => _ = first_error.get_or_insert_with(|| err.clone()),
            }
        }
        if active && (first_error.is_none() || still_running) {
            continue;
        }
        for child in child_entities {
            commands.entity(child).try_despawn();
        }
        if first_error.is_none() && !run.options.screenshots && !recorded.is_empty() {
            *run_phase = DemoRunPhase::Finalizing;
            commands.entity(run_entity).insert((
                OperationState::Running,
                PendingDemoFinalizeManifest {
                    out_dir: run.options.out_dir.clone(),
                    recorded,
                },
            ));
            if let Some(wake) = wake.as_ref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let result = first_error.map_or(Ok(()), Err);
        let state = result
            .as_ref()
            .map_or(OperationState::Failed, |_| OperationState::Succeeded);
        *run_phase = DemoRunPhase::Done;
        commands.entity(run_entity).insert(state);
        completed.write(DemoRunCompleted::from((run_entity, run, result)));
    }
}

fn collect_finalize(
    mut runs: Query<
        RunOutcome<DemoFinalizeManifestOutcome>,
        BlockingOutcomeFilter<DemoFinalizeManifestOutcome>,
    >,
    mut completed: MessageWriter<DemoRunCompleted>,
    mut commands: Commands,
) {
    for mut item in &mut runs {
        commands.entity(item.entity).remove::<(
            DemoFinalizeManifestOutcome,
            BlockingTaskFailed<DemoFinalizeManifestOutcome>,
        )>();
        *item.phase = DemoRunPhase::Done;
        let result = match (item.outcome, item.failed) {
            (Some(outcome), _) => outcome.0.clone(),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let state = result
            .as_ref()
            .map_or(OperationState::Failed, |_| OperationState::Succeeded);
        commands.entity(item.entity).insert(state);
        completed.write(DemoRunCompleted::from((item.entity, &*item.run, result)));
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::thread;
    use std::time::Duration;

    use bevy_ecs::template::EntityTemplate;
    use ron::extensions::Extensions;
    use vmux_ecs::time::TimePlugin;

    use super::super::spec::ScenarioCatalog;
    use super::super::{DemoOptions, DemoRunBoundTemplate};
    use super::*;

    fn test_catalog() -> ScenarioCatalog {
        ron::Options::default()
            .with_default_extension(Extensions::IMPLICIT_SOME)
            .from_str(
                r#"(
                defaults: (
                    target_duration_sec: 20.0,
                    max_width: 1440,
                    profile: "gregor",
                    appearance_mode: "light",
                    appearance_preset: "default",
                    locale: "en-US",
                    desktop_binary: "vmux_desktop",
                    cli_binary: "vmux",
                    internal_scheme: "vmux://",
                ),
                agents: [],
                demos: [],
                screenshots: [],
            )"#,
            )
            .expect("parse empty catalog")
    }

    #[test]
    fn scheduler_respects_concurrency_cap_and_exclusive_tasks() {
        let mut app = App::new();
        app.add_systems(Update, dispatch);
        let root_op = app.world_mut().spawn_empty().id();
        let base_template = DemoRunBoundTemplate {
            root_op: EntityTemplate::from(root_op),
            attempt: 1,
            root: PathBuf::from("/tmp"),
            options: DemoOptions {
                jobs: 1,
                screenshots: true,
                ..Default::default()
            },
        };
        let mut patched = base_template.clone_template();
        patched.options.jobs = 2;
        let bound = app
            .world_mut()
            .spawn_empty()
            .build_template(&patched)
            .expect("build DemoRunBound from patched template");
        let run = app
            .world_mut()
            .spawn((
                DemoRunPhase::Executing,
                bound,
                DemoRunCatalog {
                    catalog: test_catalog(),
                    wallpaper: PathBuf::from("/tmp/wall.png"),
                },
                children![
                    (
                        DemoTask {
                            slug: "sim".into(),
                            exclusive: true,
                        },
                        DemoTaskPhase::Queued,
                    ),
                    (
                        DemoTask {
                            slug: "a".into(),
                            exclusive: false,
                        },
                        DemoTaskPhase::Queued,
                    ),
                    (
                        DemoTask {
                            slug: "b".into(),
                            exclusive: false,
                        },
                        DemoTaskPhase::Queued,
                    ),
                    (
                        DemoTask {
                            slug: "c".into(),
                            exclusive: false,
                        },
                        DemoTaskPhase::Queued,
                    ),
                ],
            ))
            .id();
        let task_entities: Vec<Entity> = app.world().get::<Children>(run).unwrap().iter().collect();
        let [sim, a, b, c] = [
            task_entities[0],
            task_entities[1],
            task_entities[2],
            task_entities[3],
        ];

        app.update();
        assert_eq!(
            *app.world().get::<DemoTaskPhase>(sim).unwrap(),
            DemoTaskPhase::Running
        );
        assert_eq!(
            *app.world().get::<DemoTaskPhase>(a).unwrap(),
            DemoTaskPhase::Queued
        );
        assert_eq!(
            *app.world().get::<DemoTaskPhase>(b).unwrap(),
            DemoTaskPhase::Queued
        );

        *app.world_mut().get_mut::<DemoTaskPhase>(sim).unwrap() = DemoTaskPhase::Succeeded;
        app.update();
        let running: Vec<&str> = [a, b, c]
            .into_iter()
            .filter_map(|e| {
                let t = app.world().get::<DemoTask>(e)?;
                let p = app.world().get::<DemoTaskPhase>(e)?;
                (*p == DemoTaskPhase::Running).then_some(t.slug.as_str())
            })
            .collect();
        assert_eq!(running.len(), 2);
    }

    #[test]
    fn demo_load_job_executes_through_job_plugin_with_operation_bundle() {
        let dir = tempfile::tempdir().expect("tempdir");
        let spec_path = dir.path().join("scenarios.ron");
        fs::write(
            &spec_path,
            r#"(
                defaults: (
                    target_duration_sec: 20.0,
                    max_width: 1440,
                    profile: "gregor",
                    appearance_mode: "light",
                    appearance_preset: "default",
                    locale: "en-US",
                    desktop_binary: "vmux_desktop",
                    cli_binary: "vmux",
                    internal_scheme: "app://",
                ),
                agents: [],
                demos: [],
                screenshots: [],
            )"#,
        )
        .expect("write spec");
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            DemoSchedulerPlugin,
        ));
        let run = app
            .world_mut()
            .spawn((
                OperationBundle::named("demo.run"),
                DemoRunPhase::Loading,
                DemoRunBound {
                    root_op: Entity::PLACEHOLDER,
                    attempt: 1,
                    root: dir.path().to_path_buf(),
                    options: DemoOptions {
                        jobs: 1,
                        screenshots: true,
                        out_dir: dir.path().join("out"),
                        ..Default::default()
                    },
                },
                PendingDemoLoad {
                    root: dir.path().to_path_buf(),
                    spec: spec_path,
                    demos_ron: dir.path().join("demos.ron"),
                    out_dir: dir.path().join("out"),
                    wallpaper: None,
                },
            ))
            .id();
        for _ in 0..80 {
            app.update();
            if *app.world().get::<DemoRunPhase>(run).unwrap() == DemoRunPhase::Done {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert_eq!(
            *app.world().get::<DemoRunPhase>(run).unwrap(),
            DemoRunPhase::Done
        );
    }
}
