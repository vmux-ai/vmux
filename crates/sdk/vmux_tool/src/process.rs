use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Output;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::process::{BoundedProcess, BoundedProcessOptions};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};
use vmux_path::{ExecutableSearchPaths, SystemPathEnv};

use crate::io::{CleanupIoData, CleanupIoFilter, PendingIoData, PendingIoFilter};
use crate::platform::{PreparedCommand, ResolvedExecutable};

#[derive(Resource)]
struct RegisteredProcessIo;

pub struct ProcessIoPlugin;

impl Plugin for ProcessIoPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredProcessIo>() {
            return;
        }
        app.insert_resource(RegisteredProcessIo)
            .add_plugins(WorkerTaskPlugin::<ExecuteOutcome>::default())
            .add_systems(Update, submit_execute.in_set(JobSet::Submit))
            .add_systems(
                PostUpdate,
                cleanup_request::<Execute>.in_set(JobSet::Cleanup),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: Component>(
    requests: Query<CleanupIoData, CleanupIoFilter<In>>,
    mut commands: Commands,
) {
    for row in &requests {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<In>();
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Execute {
    pub program: String,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
    pub timeout: Duration,
}

#[derive(Component)]
pub struct ExecuteOutcome(pub Result<Option<ProcessOutput>, String>);

fn submit_execute(
    pending: Query<PendingIoData<Execute>, PendingIoFilter<ExecuteOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for row in &pending {
        if !matches!(row.state, OperationState::Pending | OperationState::Running) {
            commands.entity(row.entity).try_remove::<Execute>();
            continue;
        }
        if row.policy == Some(&OperationPolicy::SerializePerTarget) && !row.admitted {
            continue;
        }
        let entity = row.entity;
        let job = row.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("process execution canceled".into());
                    }
                    let Some(program) = ResolvedExecutable::from(job.program.as_str()).0 else {
                        return Ok(None);
                    };
                    let mut command =
                        PreparedCommand::from((program.as_path(), job.arguments.as_slice())).0;
                    let path_env = env::join_paths(Vec::<PathBuf>::from(ExecutableSearchPaths))
                        .unwrap_or_else(|_| {
                            Option::<OsString>::from(SystemPathEnv).unwrap_or_default()
                        });
                    command.envs(job.environment).env("PATH", path_env);
                    let options = BoundedProcessOptions {
                        grace: Duration::ZERO,
                        drain_timeout: Duration::from_millis(250),
                        ..BoundedProcessOptions::from((
                            job.timeout.min(Duration::from_secs(1200)),
                            1024 * 1024,
                        ))
                    };
                    let cancel_check = cancel.clone();
                    BoundedProcess::try_from((command, options, move || bool::from(&cancel_check)))
                        .map(|process| Output::from(process.0))
                        .map(|output| Some(ProcessOutput(output)))
                        .map_err(|error| error.to_string())
                })();
                ExecuteOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Execute>()
                .try_insert(OperationState::Running);
        }
    }
}

pub struct ProcessOutput(pub Output);

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs;
    use std::thread;
    use std::time::Instant;

    use super::*;

    fn run_execute(input: Execute) -> Result<Option<ProcessOutput>, String> {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            ProcessIoPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn((
                vmux_ecs::OperationBundle::try_new("test.execute")
                    .unwrap()
                    .running(),
                vmux_ecs::OperationRetained,
                input,
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.update();
            if let Some(outcome) = app.world_mut().entity_mut(entity).take::<ExecuteOutcome>() {
                return outcome.0;
            }
            assert!(
                Instant::now() < deadline,
                "process execution did not finish"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    struct EscapedPipe {
        directory: tempfile::TempDir,
    }

    impl EscapedPipe {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            fs::write(
                directory.path().join("holder.py"),
                r#"
import pathlib, sys, time
root = pathlib.Path(sys.argv[1])
root.joinpath('started').write_text('ready')
deadline = time.monotonic() + 8
while not root.joinpath('stop').exists() and time.monotonic() < deadline:
    time.sleep(0.005)
root.joinpath('finished').write_text('done')
"#,
            )
            .unwrap();
            Self { directory }
        }

        fn execute(&self, waiting_parent: bool) -> Execute {
            let script = r#"
import pathlib, subprocess, sys, time
root = pathlib.Path(sys.argv[1])
subprocess.Popen([sys.executable, str(root / 'holder.py'), str(root)], start_new_session=True)
while not root.joinpath('started').exists():
    time.sleep(0.005)
sys.stdout.write('parent-ready')
sys.stdout.flush()
if sys.argv[2] == 'wait':
    time.sleep(8)
"#;
            Execute {
                program: "python3".into(),
                arguments: vec![
                    "-c".into(),
                    script.into(),
                    self.directory.path().to_str().unwrap().into(),
                    if waiting_parent { "wait" } else { "exit" }.into(),
                ],
                environment: Vec::new(),
                timeout: if waiting_parent {
                    Duration::from_millis(750)
                } else {
                    Duration::from_secs(4)
                },
            }
        }
    }

    impl Drop for EscapedPipe {
        fn drop(&mut self) {
            fs::write(self.directory.path().join("stop"), "stop").unwrap();
            let deadline = Instant::now() + Duration::from_secs(2);
            while !self.directory.path().join("finished").exists() {
                assert!(
                    Instant::now() < deadline,
                    "escaped fixture process did not finish"
                );
                thread::sleep(Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn process_output_drain_cannot_wait_for_an_escaped_descendant_pipe() {
        for waiting_parent in [false, true] {
            let fixture = EscapedPipe::new();
            let start = Instant::now();
            let result = run_execute(fixture.execute(waiting_parent));
            assert!(
                fixture.directory.path().join("started").exists(),
                "fixture must exercise inherited open pipes"
            );
            assert!(
                result.is_err(),
                "escaped output ownership must not be reported as successful drain"
            );
            assert!(
                start.elapsed() < Duration::from_secs(3),
                "process timeout or completed-child drain must close owned pipes promptly"
            );
        }
    }

    #[test]
    fn native_process_capture_drains_both_streams_and_refuses_oversized_output() {
        let result = run_execute(Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import sys; sys.stdout.write('stdout-end'); sys.stderr.write('stderr-end')".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        })
        .unwrap()
        .expect("Python fixture executable is required");
        assert!(result.0.status.success());
        assert_eq!(result.0.stdout, b"stdout-end");
        assert_eq!(result.0.stderr, b"stderr-end");
        let result = run_execute(Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import sys; sys.stdout.write('x' * (2 * 1024 * 1024))".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        });
        assert!(result.is_err());
    }

    #[test]
    fn process_environment_is_scoped_to_the_requested_invocation() {
        let directory = tempfile::tempdir().unwrap();
        let inherited = env::var("GOBIN").unwrap_or_else(|_| "unconfigured".into());
        let destination = directory.path().join("installed-command");
        let result = run_execute(Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import os, pathlib; pathlib.Path(os.environ['GOBIN']).write_bytes(b'scoped-install')".into(),
            ],
            environment: vec![("GOBIN".into(), destination.to_string_lossy().into_owned())],
            timeout: Duration::from_secs(5),
        })
        .unwrap()
        .expect("Python fixture executable is required");
        assert!(result.0.status.success());
        assert_eq!(fs::read(destination).unwrap(), b"scoped-install");
        let result = run_execute(Execute {
            program: "python3".into(),
            arguments: vec![
                "-c".into(),
                "import os, sys; sys.stdout.write(os.environ.get('GOBIN', 'unconfigured'))".into(),
            ],
            environment: Vec::new(),
            timeout: Duration::from_secs(5),
        })
        .unwrap()
        .expect("Python fixture executable is required");
        assert_eq!(result.0.stdout, inherited.as_bytes());
    }
}
