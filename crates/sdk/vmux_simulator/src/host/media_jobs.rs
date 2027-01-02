use std::io::{self, Read};
use std::path::PathBuf;
use std::process::Child;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};

use super::media::TempMediaPath;
use super::media_tools::{PngVisualDiff, VisualDiffOutcome};
use crate::platform::{ChildInterrupted, InterruptedStatus, ProcessGroupKilled};
use crate::storage::axe::AxeScreenshot;
use crate::storage::simctl::{BoundedProcess, RecordingOutput};

pub(super) const CONSOLE_LOG_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const MAX_LOG_STDOUT_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const MAX_LOG_STDERR_BYTES: u64 = 256 * 1024;
pub(super) const UI_CONFIG_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

pub(super) struct SimulatorMediaJobsPlugin;

impl Plugin for SimulatorMediaJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<StopRecordingOutcome>::default(),
            WorkerTaskPlugin::<ScreenshotOutcome>::default(),
            WorkerTaskPlugin::<VisualDiffTaskOutcome>::default(),
            WorkerTaskPlugin::<BoundedCommandOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_stop_recording,
                submit_screenshot,
                submit_visual_diff,
                submit_bounded_command,
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingStopRecording {
    pub(super) handle: Arc<AsyncChannel<Child>>,
    pub(super) verify_output: Option<PathBuf>,
}

impl From<(Option<Child>, Option<PathBuf>)> for PendingStopRecording {
    fn from((child, verify_output): (Option<Child>, Option<PathBuf>)) -> Self {
        let (sender, receiver) = ChannelSender::bounded(1);
        if let Some(child) = child {
            let _ = sender.send(child);
        }
        Self {
            handle: Arc::new(receiver),
            verify_output,
        }
    }
}

#[derive(Component, Clone)]
pub(super) struct StopRecordingOutcome(pub(super) Result<(), String>);

#[derive(Component, Clone)]
pub(super) struct PendingScreenshot {
    pub(super) axe: PathBuf,
    pub(super) udid: String,
    pub(super) path: PathBuf,
}

#[derive(Component, Clone)]
pub(super) struct ScreenshotOutcome(pub(super) Result<Vec<u8>, String>);

#[derive(Component, Clone)]
pub(super) struct PendingVisualDiff {
    pub(super) baseline_path: PathBuf,
    pub(super) current_path: Option<PathBuf>,
    pub(super) capture: Option<(PathBuf, String)>,
    pub(super) diff_output: Option<PathBuf>,
}

#[derive(Clone)]
pub(super) struct VisualDiffSaved {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) mismatched_pixels: u64,
    pub(super) total_pixels: u64,
    pub(super) diff_ratio_bps: u32,
    pub(super) diff_path: PathBuf,
}

#[derive(Component, Clone)]
pub(super) struct VisualDiffTaskOutcome(pub(super) Result<VisualDiffSaved, String>);

#[derive(Component, Clone)]
pub(super) struct PendingBoundedCommand {
    pub(super) program: String,
    pub(super) args: Vec<String>,
    pub(super) timeout: Duration,
    pub(super) max_stdout: u64,
}

#[derive(Component, Clone)]
pub(super) struct BoundedCommandOutcome(pub(super) Result<(Vec<u8>, Vec<u8>, bool), String>);

fn submit_stop_recording(
    pending: Populated<
        (Entity, &PendingStopRecording, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<StopRecordingOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = (|| -> Result<(), String> {
                    let Some(mut child) = job.handle.try_recv() else {
                        return if job.verify_output.is_some() {
                            Err("simulator recording handle already closed".to_string())
                        } else {
                            Ok(())
                        };
                    };
                    let _ = ChildInterrupted::from(&child);
                    let deadline = Instant::from(&Clock::default()) + Duration::from_secs(5);
                    let mut stopped = false;
                    while Instant::from(&Clock::default()) < deadline {
                        match child.try_wait() {
                            Ok(Some(status)) => {
                                if status.success() || InterruptedStatus::from(status).0 {
                                    stopped = true;
                                    break;
                                }
                                return Err(format!("simulator recording exited with {status}"));
                            }
                            Ok(None) => thread::sleep(Duration::from_millis(40)),
                            Err(error) => {
                                return Err(format!(
                                    "could not wait for simulator recording: {error}"
                                ));
                            }
                        }
                    }
                    if !stopped {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(
                            "simulator recording timed out during stop and was force-killed"
                                .to_string(),
                        );
                    }
                    if let Some(path) = job.verify_output {
                        Result::from(RecordingOutput(&path))?;
                    }
                    Ok(())
                })();
                StopRecordingOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingStopRecording>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_screenshot(
    pending: Populated<
        (Entity, &PendingScreenshot, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<ScreenshotOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = Result::<Vec<u8>, String>::from(AxeScreenshot {
                    axe: &job.axe,
                    udid: &job.udid,
                    output: &job.path,
                    max_bytes: MAX_MEDIA_READ_BYTES,
                    remove_after: false,
                });
                ScreenshotOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingScreenshot>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_visual_diff(
    pending: Populated<
        (Entity, &PendingVisualDiff, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<VisualDiffTaskOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = (|| -> Result<VisualDiffSaved, String> {
                    let baseline = Vec::<u8>::try_from(vmux_path::BoundedRegular(
                        job.baseline_path.as_ref(),
                        MAX_MEDIA_READ_BYTES,
                    ))
                    .map_err(|error| {
                        format!("could not read {}: {error}", job.baseline_path.display())
                    })?;
                    let current_bytes = if let Some(path) = job.current_path {
                        Vec::<u8>::try_from(vmux_path::BoundedRegular(
                            path.as_ref(),
                            MAX_MEDIA_READ_BYTES,
                        ))
                        .map_err(|error| format!("could not read {}: {error}", path.display()))?
                    } else if let Some((axe, udid)) = job.capture {
                        let temp = PathBuf::from(TempMediaPath("diff-current", "png"));
                        Result::<Vec<u8>, String>::from(AxeScreenshot {
                            axe: &axe,
                            udid: &udid,
                            output: &temp,
                            max_bytes: MAX_MEDIA_READ_BYTES,
                            remove_after: true,
                        })?
                    } else {
                        return Err("no current screenshot source available".to_string());
                    };
                    let outcome = VisualDiffOutcome::try_from(PngVisualDiff {
                        baseline: &baseline,
                        current: &current_bytes,
                        channel_threshold: 4,
                    })?;
                    let diff_path = job
                        .diff_output
                        .unwrap_or_else(|| PathBuf::from(TempMediaPath("diff", "png")));
                    vmux_path::AtomicPublication::from((
                        diff_path.as_ref(),
                        outcome.diff_png.as_ref(),
                    ))
                    .result
                    .map_err(|error| format!("could not write {}: {error}", diff_path.display()))?;
                    Ok(VisualDiffSaved {
                        width: outcome.width,
                        height: outcome.height,
                        mismatched_pixels: outcome.mismatched_pixels,
                        total_pixels: outcome.total_pixels,
                        diff_ratio_bps: outcome.diff_ratio_bps,
                        diff_path,
                    })
                })();
                VisualDiffTaskOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingVisualDiff>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_bounded_command(
    pending: Populated<
        (Entity, &PendingBoundedCommand, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<BoundedCommandOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Process,
            move |_| {
                let result = (|| -> Result<(Vec<u8>, Vec<u8>, bool), String> {
                    let mut child = Child::try_from(BoundedProcess {
                        program: &job.program,
                        args: &job.args,
                    })?;
                    let mut stdout = child.stdout.take();
                    let mut stderr = child.stderr.take();
                    let max_stdout = job.max_stdout;
                    let timeout = job.timeout;
                    thread::scope(|scope| {
                        let stdout_reader = scope.spawn(move || {
                            let mut buf = Vec::new();
                            if let Some(mut pipe) = stdout.take() {
                                let _ = (&mut pipe).take(max_stdout + 1).read_to_end(&mut buf);
                                let _ = io::copy(&mut pipe, &mut io::sink());
                            }
                            buf
                        });
                        let stderr_reader = scope.spawn(move || {
                            let mut buf = Vec::new();
                            if let Some(mut pipe) = stderr.take() {
                                let _ =
                                    (&mut pipe).take(MAX_LOG_STDERR_BYTES).read_to_end(&mut buf);
                                let _ = io::copy(&mut pipe, &mut io::sink());
                            }
                            buf
                        });
                        let deadline = Instant::from(&Clock::default()) + timeout;
                        let status = loop {
                            match child.try_wait() {
                                Ok(Some(status)) => break status,
                                Ok(None) if Instant::from(&Clock::default()) >= deadline => {
                                    let _ = ProcessGroupKilled::from(&child);
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    let _ = stdout_reader.join();
                                    let _ = stderr_reader.join();
                                    return Err(format!(
                                        "simulator console logs timed out after {}s",
                                        timeout.as_secs()
                                    ));
                                }
                                Ok(None) => thread::sleep(Duration::from_millis(25)),
                                Err(error) => {
                                    let _ = ProcessGroupKilled::from(&child);
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    let _ = stdout_reader.join();
                                    let _ = stderr_reader.join();
                                    return Err(format!(
                                        "could not wait for simulator console logs: {error}"
                                    ));
                                }
                            }
                        };
                        let mut out = stdout_reader.join().unwrap_or_default();
                        if out.len() as u64 > max_stdout {
                            out.truncate(max_stdout as usize);
                        }
                        let err = stderr_reader.join().unwrap_or_default();
                        Ok((out, err, status.success()))
                    })
                })();
                BoundedCommandOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingBoundedCommand>()
                .try_insert(OperationState::Running);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;

    use super::*;
    use vmux_ecs::OperationBundle;
    use vmux_test::{Driver, TempDir};

    fn run_bounded_command(cmd: PendingBoundedCommand) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            SimulatorMediaJobsPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn((OperationBundle::named("test-bounded-command"), cmd))
            .id();
        Driver(&mut app)
            .drive_until(Duration::from_secs(10), |world| {
                world.get::<BoundedCommandOutcome>(entity).is_some()
            })
            .expect("bounded command timed out");
        app.world()
            .get::<BoundedCommandOutcome>(entity)
            .unwrap()
            .0
            .clone()
    }

    #[test]
    fn read_bytes_rejects_symlinks_and_fifos() {
        let dir = TempDir::new("vmux-sim-media-test").unwrap();
        let target = dir.write_file("target.bin", b"hello").unwrap();
        let link = dir.join("link.bin");
        symlink(&target, &link).unwrap();
        assert!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                link.as_ref(),
                MAX_MEDIA_READ_BYTES
            ))
            .is_err()
        );

        let fifo = dir.join("pipe.bin");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                fifo.as_ref(),
                MAX_MEDIA_READ_BYTES
            ))
            .is_err()
        );
    }

    #[test]
    fn bounded_output_times_out_and_caps_stdout() {
        let started = Instant::from(&Clock::default());
        let err = run_bounded_command(PendingBoundedCommand {
            program: "sh".to_string(),
            args: vec!["-c".to_string(), "sleep 30".to_string()],
            timeout: Duration::from_millis(150),
            max_stdout: 1024,
        })
        .unwrap_err();
        assert!(err.contains("timed out"));
        assert!(
            Instant::from(&Clock::default()).saturating_duration_since(started)
                < Duration::from_secs(5)
        );

        let (out, _, ok) = run_bounded_command(PendingBoundedCommand {
            program: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                "head -c 4096 /dev/zero | tr '\\0' 'a'".to_string(),
            ],
            timeout: Duration::from_secs(5),
            max_stdout: 512,
        })
        .unwrap();
        assert!(ok);
        assert_eq!(out.len(), 512);
    }
}
