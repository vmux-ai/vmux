use std::collections::BTreeSet;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationBundle, OperationState};
use vmux_job::{JobPlugin, JobRequest, JobResult};

use crate::driver::demo::{
    DemoCaptureShotJob, DemoDriver, DemoFinalizeManifestJob, DemoLoadJob, DemoRecordVideoJob,
};
use crate::execution::Failure;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::{Completion, ExecutionSet, Mailbox, NativeSubmitted};

use super::DemoRecordStep;
use super::spec::{DemoSpec, ScenarioCatalog, ScreenshotSpec};
use super::sync::RecordedDemo;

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
        app.add_plugins((
            JobPlugin::<DemoLoadJob>::default(),
            JobPlugin::<DemoCaptureShotJob>::default(),
            JobPlugin::<DemoRecordVideoJob>::default(),
            JobPlugin::<DemoFinalizeManifestJob>::default(),
        ))
        .configure_sets(
            Update,
            (
                DemoPhase::Intake,
                DemoPhase::CollectLoad,
                DemoPhase::CollectTasks,
                DemoPhase::Dispatch,
                DemoPhase::Finalize,
            )
                .chain()
                .in_set(ExecutionSet::RunNative),
        )
        .add_systems(Update, intake.in_set(DemoPhase::Intake))
        .add_systems(Update, collect_load.in_set(DemoPhase::CollectLoad))
        .add_systems(
            Update,
            (collect_shot_tasks, collect_video_tasks, collect_finalize)
                .in_set(DemoPhase::CollectTasks),
        )
        .add_systems(Update, dispatch.in_set(DemoPhase::Dispatch))
        .add_systems(Update, finalize.in_set(DemoPhase::Finalize));
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum DemoRunPhase {
    Loading,
    Executing,
    Finalizing,
    Done,
}

#[derive(Component, Clone, Debug)]
struct DemoRunBound {
    root_op: Entity,
    attempt: u64,
    root: PathBuf,
    out_dir: PathBuf,
    jobs: usize,
    screenshots: bool,
    only: Vec<String>,
    app_bundle: Option<PathBuf>,
    web_dist: Option<PathBuf>,
}

#[derive(Component, Clone, Debug)]
struct DemoRunCatalog {
    catalog: ScenarioCatalog,
    wallpaper: PathBuf,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
enum DemoTaskPhase {
    Queued,
    Running,
    Succeeded,
    Failed(String),
}

#[derive(Component, Clone, Debug)]
struct DemoTask {
    slug: String,
    exclusive: bool,
}

#[derive(Component, Clone, Debug)]
struct DemoTaskShot(ScreenshotSpec);

#[derive(Component, Clone, Debug)]
struct DemoTaskVideo(DemoSpec);

#[derive(Component, Clone, Debug)]
struct DemoTaskRecorded(RecordedDemo);

type DispatchTasks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static DemoTask,
        &'static mut DemoTaskPhase,
        Option<&'static DemoTaskShot>,
        Option<&'static DemoTaskVideo>,
    ),
>;

type FinalizeTasks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static DemoTaskPhase,
        Option<&'static DemoTaskRecorded>,
    ),
>;

fn intake(
    steps: NativeReady<DemoRecordStep>,
    mut runner: NativeRunner,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let options = step.0.clone();
        let is_utility = options.validate_only
            || options.verify_cdn
            || options.sync_manifest.is_some()
            || options.publish_manifest.is_some();
        if is_utility {
            if runner.spawn(
                entity,
                parent,
                attempt,
                captured,
                checkout,
                settings,
                "Run declarative website demo utility",
                move |checkout, _, _, _, _| DemoDriver::execute_utility(checkout, &options),
            ) {
                break;
            }
            continue;
        }
        commands.entity(entity).insert((
            NativeSubmitted,
            OperationBundle::named("demo.run"),
            DemoRunPhase::Loading,
            DemoRunBound {
                root_op: captured.root,
                attempt: attempt.0,
                root: checkout.root.clone(),
                out_dir: options.out_dir.clone(),
                jobs: options.jobs.max(1),
                screenshots: options.screenshots,
                only: options.only.clone(),
                app_bundle: options.app_bundle.clone(),
                web_dist: options.web_dist.clone(),
            },
            JobRequest(DemoLoadJob {
                root: checkout.root.clone(),
                spec: options.spec,
                demos_ron: options.demos_ron,
                out_dir: options.out_dir,
                wallpaper: options.wallpaper,
            }),
        ));
        if let Some(wake) = wake.as_ref() {
            wake.0.wake_by_ref();
        }
        break;
    }
}

fn collect_load(
    mut runs: Query<(
        Entity,
        &mut DemoRunBound,
        &mut DemoRunPhase,
        &JobResult<DemoLoadJob>,
    )>,
    mailbox: Option<Res<Mailbox>>,
    mut commands: Commands,
) {
    for (run_entity, mut run, mut phase, result) in &mut runs {
        commands
            .entity(run_entity)
            .remove::<JobResult<DemoLoadJob>>();
        let loaded = match &result.0 {
            Ok(Ok(loaded)) => loaded.clone(),
            Ok(Err(error)) | Err(error) => {
                *phase = DemoRunPhase::Done;
                if let Some(mailbox) = mailbox.as_ref() {
                    let _ = mailbox.sender.send(Completion {
                        entity: run_entity,
                        context: run.root_op,
                        attempt: run.attempt,
                        result: Err(Failure::message(error.clone())),
                    });
                    mailbox.wake.unpark();
                }
                continue;
            }
        };
        let selected: BTreeSet<&str> = run.only.iter().map(String::as_str).collect();
        if run.screenshots {
            for shot in &loaded.catalog.screenshots {
                if !selected.is_empty() && !selected.contains(shot.slug.as_str()) {
                    continue;
                }
                commands.spawn((
                    OperationBundle::named("demo.shot"),
                    Name::new(format!("demo-shot-{}", shot.slug)),
                    ChildOf(run_entity),
                    DemoTask {
                        slug: shot.slug.clone(),
                        exclusive: shot._kind == "simulator",
                    },
                    DemoTaskPhase::Queued,
                    DemoTaskShot(shot.clone()),
                ));
            }
        } else {
            for demo in &loaded.catalog.demos {
                if !selected.is_empty() && !selected.contains(demo.slug.as_str()) {
                    continue;
                }
                commands.spawn((
                    OperationBundle::named("demo.video"),
                    Name::new(format!("demo-video-{}", demo.slug)),
                    ChildOf(run_entity),
                    DemoTask {
                        slug: demo.slug.clone(),
                        exclusive: demo.boot_vm,
                    },
                    DemoTaskPhase::Queued,
                    DemoTaskVideo(demo.clone()),
                ));
            }
        }
        run.out_dir = loaded.out_dir;
        *phase = DemoRunPhase::Executing;
        commands.entity(run_entity).insert(DemoRunCatalog {
            catalog: loaded.catalog,
            wallpaper: loaded.wallpaper,
        });
    }
}

fn collect_shot_tasks(
    mut tasks: Query<(
        Entity,
        &DemoTask,
        &mut DemoTaskPhase,
        &JobResult<DemoCaptureShotJob>,
    )>,
    mut commands: Commands,
) {
    for (entity, task, mut phase, result) in &mut tasks {
        commands
            .entity(entity)
            .remove::<JobResult<DemoCaptureShotJob>>();
        *phase = match &result.0 {
            Ok(Ok(_)) => {
                commands.entity(entity).insert(OperationState::Succeeded);
                DemoTaskPhase::Succeeded
            }
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(OperationState::Failed);
                DemoTaskPhase::Failed(format!("[{}] {error}", task.slug))
            }
        };
    }
}

fn collect_video_tasks(
    mut tasks: Query<(
        Entity,
        &DemoTask,
        &mut DemoTaskPhase,
        &JobResult<DemoRecordVideoJob>,
    )>,
    mut commands: Commands,
) {
    for (entity, task, mut phase, result) in &mut tasks {
        commands
            .entity(entity)
            .remove::<JobResult<DemoRecordVideoJob>>();
        match &result.0 {
            Ok(Ok(recorded)) => {
                *phase = DemoTaskPhase::Succeeded;
                commands.entity(entity).insert((
                    OperationState::Succeeded,
                    DemoTaskRecorded(recorded.clone()),
                ));
            }
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(OperationState::Failed);
                *phase = DemoTaskPhase::Failed(format!("[{}] {error}", task.slug));
            }
        }
    }
}

fn dispatch(
    runs: Query<(Entity, &DemoRunBound, &DemoRunPhase, &DemoRunCatalog)>,
    mut tasks: DispatchTasks,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (run_entity, run, run_phase, catalog_res) in &runs {
        if *run_phase != DemoRunPhase::Executing {
            continue;
        }
        let mut running = 0usize;
        let mut exclusive_running = false;
        let mut has_failed = false;
        for (_, parent, task, phase, _, _) in &tasks {
            if parent.parent() != run_entity {
                continue;
            }
            match *phase {
                DemoTaskPhase::Running => {
                    running += 1;
                    if task.exclusive {
                        exclusive_running = true;
                    }
                }
                DemoTaskPhase::Failed(_) => has_failed = true,
                DemoTaskPhase::Queued | DemoTaskPhase::Succeeded => {}
            }
        }
        if exclusive_running || has_failed {
            continue;
        }
        let limit = run.jobs.max(1);
        for (task_entity, parent, task, mut phase, shot, video) in &mut tasks {
            if parent.parent() != run_entity || *phase != DemoTaskPhase::Queued {
                continue;
            }
            if task.exclusive {
                if running > 0 {
                    continue;
                }
                running += 1;
                exclusive_running = true;
            } else {
                if running >= limit {
                    break;
                }
                running += 1;
            }
            *phase = DemoTaskPhase::Running;
            if let Some(shot) = shot {
                commands.entity(task_entity).insert((
                    OperationState::Running,
                    JobRequest(DemoCaptureShotJob {
                        shot: shot.0.clone(),
                        catalog: catalog_res.catalog.clone(),
                        root: run.root.clone(),
                        wallpaper: catalog_res.wallpaper.clone(),
                        app_bundle: run.app_bundle.clone(),
                        web_dist: run.web_dist.clone(),
                    }),
                ));
            } else if let Some(video) = video {
                commands.entity(task_entity).insert((
                    OperationState::Running,
                    JobRequest(DemoRecordVideoJob {
                        demo: video.0.clone(),
                        catalog: catalog_res.catalog.clone(),
                        root: run.root.clone(),
                        wallpaper: catalog_res.wallpaper.clone(),
                        out_dir: run.out_dir.clone(),
                        app_bundle: run.app_bundle.clone(),
                        web_dist: run.web_dist.clone(),
                    }),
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
    tasks: FinalizeTasks,
    mailbox: Option<Res<Mailbox>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (run_entity, run, mut run_phase) in &mut runs {
        if *run_phase != DemoRunPhase::Executing {
            continue;
        }
        let mut active = false;
        let mut first_error = None;
        let mut recorded = Vec::new();
        let mut child_entities = Vec::new();
        for (task_entity, parent, phase, meta) in &tasks {
            if parent.parent() != run_entity {
                continue;
            }
            child_entities.push(task_entity);
            match phase {
                DemoTaskPhase::Queued | DemoTaskPhase::Running => active = true,
                DemoTaskPhase::Succeeded => {
                    if let Some(meta) = meta {
                        recorded.push(meta.0.clone());
                    }
                }
                DemoTaskPhase::Failed(err) => {
                    if first_error.is_none() {
                        first_error = Some(err.clone());
                    }
                }
            }
        }
        if active && first_error.is_none() {
            continue;
        }
        if first_error.is_some() && active {
            let still_running = tasks.iter().any(|(_, parent, phase, _)| {
                parent.parent() == run_entity && *phase == DemoTaskPhase::Running
            });
            if still_running {
                continue;
            }
        }
        for child in child_entities {
            commands.entity(child).despawn();
        }
        if let Some(err) = first_error {
            *run_phase = DemoRunPhase::Done;
            if let Some(mailbox) = mailbox.as_ref() {
                let _ = mailbox.sender.send(Completion {
                    entity: run_entity,
                    context: run.root_op,
                    attempt: run.attempt,
                    result: Err(Failure::message(err)),
                });
                mailbox.wake.unpark();
            }
            continue;
        }
        if !run.screenshots && !recorded.is_empty() {
            *run_phase = DemoRunPhase::Finalizing;
            commands.entity(run_entity).insert((
                OperationState::Running,
                JobRequest(DemoFinalizeManifestJob {
                    out_dir: run.out_dir.clone(),
                    recorded,
                }),
            ));
            if let Some(wake) = wake.as_ref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        *run_phase = DemoRunPhase::Done;
        commands
            .entity(run_entity)
            .insert(OperationState::Succeeded);
        if let Some(mailbox) = mailbox.as_ref() {
            let _ = mailbox.sender.send(Completion {
                entity: run_entity,
                context: run.root_op,
                attempt: run.attempt,
                result: Ok(()),
            });
            mailbox.wake.unpark();
        }
    }
}

fn collect_finalize(
    mut runs: Query<(
        Entity,
        &DemoRunBound,
        &mut DemoRunPhase,
        &JobResult<DemoFinalizeManifestJob>,
    )>,
    mailbox: Option<Res<Mailbox>>,
    mut commands: Commands,
) {
    for (run_entity, run, mut run_phase, result) in &mut runs {
        commands
            .entity(run_entity)
            .remove::<JobResult<DemoFinalizeManifestJob>>();
        *run_phase = DemoRunPhase::Done;
        let outcome = match &result.0 {
            Ok(Ok(())) => {
                commands
                    .entity(run_entity)
                    .insert(OperationState::Succeeded);
                Ok(())
            }
            Ok(Err(error)) | Err(error) => {
                commands.entity(run_entity).insert(OperationState::Failed);
                Err(Failure::message(error.clone()))
            }
        };
        if let Some(mailbox) = mailbox.as_ref() {
            let _ = mailbox.sender.send(Completion {
                entity: run_entity,
                context: run.root_op,
                attempt: run.attempt,
                result: outcome,
            });
            mailbox.wake.unpark();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_catalog() -> ScenarioCatalog {
        ron::from_str(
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
        let run = app
            .world_mut()
            .spawn((
                DemoRunPhase::Executing,
                DemoRunBound {
                    root_op: Entity::PLACEHOLDER,
                    attempt: 1,
                    root: PathBuf::from("/tmp"),
                    out_dir: PathBuf::from("/tmp/out"),
                    jobs: 2,
                    screenshots: true,
                    only: vec![],
                    app_bundle: None,
                    web_dist: None,
                },
                DemoRunCatalog {
                    catalog: test_catalog(),
                    wallpaper: PathBuf::from("/tmp/wall.png"),
                },
            ))
            .id();

        let sim = app
            .world_mut()
            .spawn((
                ChildOf(run),
                DemoTask {
                    slug: "sim".into(),
                    exclusive: true,
                },
                DemoTaskPhase::Queued,
            ))
            .id();
        let a = app
            .world_mut()
            .spawn((
                ChildOf(run),
                DemoTask {
                    slug: "a".into(),
                    exclusive: false,
                },
                DemoTaskPhase::Queued,
            ))
            .id();
        let b = app
            .world_mut()
            .spawn((
                ChildOf(run),
                DemoTask {
                    slug: "b".into(),
                    exclusive: false,
                },
                DemoTaskPhase::Queued,
            ))
            .id();
        let c = app
            .world_mut()
            .spawn((
                ChildOf(run),
                DemoTask {
                    slug: "c".into(),
                    exclusive: false,
                },
                DemoTaskPhase::Queued,
            ))
            .id();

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
        std::fs::write(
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
        app.insert_resource(Mailbox::new()).add_plugins((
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
                    out_dir: dir.path().join("out"),
                    jobs: 1,
                    screenshots: true,
                    only: vec![],
                    app_bundle: None,
                    web_dist: None,
                },
                JobRequest(DemoLoadJob {
                    root: dir.path().to_path_buf(),
                    spec: spec_path,
                    demos_ron: dir.path().join("demos.ron"),
                    out_dir: dir.path().join("out"),
                    wallpaper: None,
                }),
            ))
            .id();
        for _ in 0..80 {
            app.update();
            if *app.world().get::<DemoRunPhase>(run).unwrap() == DemoRunPhase::Done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert_eq!(
            *app.world().get::<DemoRunPhase>(run).unwrap(),
            DemoRunPhase::Done
        );
    }
}
