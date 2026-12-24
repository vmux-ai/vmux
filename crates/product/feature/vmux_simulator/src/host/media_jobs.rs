use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use super::media::MediaPathGenerator;
use super::media_tools::PngVisualDiff;
use crate::platform::{Host, SimulatorPlatform};

pub(super) const CONSOLE_LOG_TIMEOUT: Duration = Duration::from_secs(20);
pub(super) const MAX_LOG_STDOUT_BYTES: u64 = 8 * 1024 * 1024;
pub(super) const MAX_LOG_STDERR_BYTES: u64 = 256 * 1024;
pub(super) const UI_CONFIG_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

pub(super) struct SimulatorMediaJobsPlugin;

impl Plugin for SimulatorMediaJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<StopRecordingOutcome>::default(),
            BlockingTaskPlugin::<ScreenshotOutcome>::default(),
            BlockingTaskPlugin::<VisualDiffTaskOutcome>::default(),
            BlockingTaskPlugin::<BoundedCommandOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_stop_recording.run_if(any_with_component::<PendingStopRecording>),
                submit_screenshot.run_if(any_with_component::<PendingScreenshot>),
                submit_visual_diff.run_if(any_with_component::<PendingVisualDiff>),
                submit_bounded_command.run_if(any_with_component::<PendingBoundedCommand>),
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingStopRecording {
    pub(super) handle: Arc<Mutex<Option<Child>>>,
    pub(super) verify_output: Option<PathBuf>,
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

type PendingStopQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingStopRecording,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<StopRecordingOutcome>>,
    ),
>;

type PendingShotQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingScreenshot, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ScreenshotOutcome>>,
    ),
>;

type PendingDiffQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingVisualDiff, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<VisualDiffTaskOutcome>>,
    ),
>;

type PendingCommandQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingBoundedCommand,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<BoundedCommandOutcome>>,
    ),
>;

fn submit_stop_recording(
    pending: PendingStopQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let result = (|| -> Result<(), String> {
                let Some(mut child) = job.handle.lock().ok().and_then(|mut guard| guard.take())
                else {
                    return if job.verify_output.is_some() {
                        Err("simulator recording handle already closed".to_string())
                    } else {
                        Ok(())
                    };
                };
                Host::interrupt_child(&child);
                let deadline = Clock::real().now() + Duration::from_secs(5);
                let mut stopped = false;
                while Clock::real().now() < deadline {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            if status.success() || Host::was_interrupted(status) {
                                stopped = true;
                                break;
                            }
                            return Err(format!("simulator recording exited with {status}"));
                        }
                        Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                        Err(error) => {
                            return Err(format!("could not wait for simulator recording: {error}"));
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
                    let metadata = fs::metadata(&path).map_err(|error| {
                        format!(
                            "simulator recording output missing at {}: {error}",
                            path.display()
                        )
                    })?;
                    if metadata.len() == 0 {
                        return Err(format!(
                            "simulator recording output is empty at {}",
                            path.display()
                        ));
                    }
                }
                Ok(())
            })();
            StopRecordingOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingStopRecording>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_screenshot(
    pending: PendingShotQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let result = (|| -> Result<Vec<u8>, String> {
                let output = Command::new(&job.axe)
                    .stdin(Stdio::null())
                    .args(["screenshot", "--udid", &job.udid, "--output"])
                    .arg(&job.path)
                    .output()
                    .map_err(|error| format!("could not capture simulator screenshot: {error}"))?;
                if !output.status.success() {
                    return Err(format!(
                        "could not capture simulator screenshot: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    ));
                }
                let _ = fs::symlink_metadata(&job.path)
                    .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
                vmux_path::BoundedFile::read_regular(&job.path, MAX_MEDIA_READ_BYTES)
                    .map_err(|error| format!("could not read simulator screenshot: {error}"))
            })();
            ScreenshotOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingScreenshot>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_visual_diff(
    pending: PendingDiffQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let result = (|| -> Result<VisualDiffSaved, String> {
                let baseline =
                    vmux_path::BoundedFile::read_regular(&job.baseline_path, MAX_MEDIA_READ_BYTES)
                        .map_err(|error| {
                            format!("could not read {}: {error}", job.baseline_path.display())
                        })?;
                let current_bytes = if let Some(path) = job.current_path {
                    vmux_path::BoundedFile::read_regular(&path, MAX_MEDIA_READ_BYTES)
                        .map_err(|error| format!("could not read {}: {error}", path.display()))?
                } else if let Some((axe, udid)) = job.capture {
                    let temp = MediaPathGenerator::temp_file("diff-current", "png");
                    let output = Command::new(&axe)
                        .stdin(Stdio::null())
                        .args(["screenshot", "--udid", &udid, "--output"])
                        .arg(&temp)
                        .output()
                        .map_err(|error| {
                            format!("could not capture simulator screenshot: {error}")
                        });
                    let captured = output.and_then(|out| {
                        if !out.status.success() {
                            return Err(format!(
                                "could not capture simulator screenshot: {}",
                                String::from_utf8_lossy(&out.stderr).trim()
                            ));
                        }
                        let _ = fs::symlink_metadata(&temp).map_err(|error| {
                            format!("could not read simulator screenshot: {error}")
                        })?;
                        vmux_path::BoundedFile::read_regular(&temp, MAX_MEDIA_READ_BYTES).map_err(
                            |error| format!("could not read simulator screenshot: {error}"),
                        )
                    });
                    let _ = fs::remove_file(&temp);
                    captured?
                } else {
                    return Err("no current screenshot source available".to_string());
                };
                let outcome = PngVisualDiff {
                    baseline: &baseline,
                    current: &current_bytes,
                    channel_threshold: 4,
                }
                .compare()?;
                let diff_path = job
                    .diff_output
                    .unwrap_or_else(|| MediaPathGenerator::temp_file("diff", "png"));
                vmux_path::AtomicFile::write(&diff_path, &outcome.diff_png)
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingVisualDiff>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_bounded_command(
    pending: PendingCommandQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Process, move || {
            let result = (|| -> Result<(Vec<u8>, Vec<u8>, bool), String> {
                let mut command = Command::new(&job.program);
                command.args(&job.args);
                Host::configure_process_group(&mut command);
                let mut child = command
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .map_err(|error| format!("could not read simulator console logs: {error}"))?;
                let mut stdout = child.stdout.take();
                let mut stderr = child.stderr.take();
                let max_stdout = job.max_stdout;
                let timeout = job.timeout;
                std::thread::scope(|scope| {
                    let stdout_reader = scope.spawn(move || {
                        let mut buf = Vec::new();
                        if let Some(mut pipe) = stdout.take() {
                            let _ = (&mut pipe).take(max_stdout + 1).read_to_end(&mut buf);
                            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                        }
                        buf
                    });
                    let stderr_reader = scope.spawn(move || {
                        let mut buf = Vec::new();
                        if let Some(mut pipe) = stderr.take() {
                            let _ = (&mut pipe).take(MAX_LOG_STDERR_BYTES).read_to_end(&mut buf);
                            let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                        }
                        buf
                    });
                    let deadline = Clock::real().now() + timeout;
                    let status = loop {
                        match child.try_wait() {
                            Ok(Some(status)) => break status,
                            Ok(None) if Clock::real().now() >= deadline => {
                                Host::kill_process_group(&child);
                                let _ = child.kill();
                                let _ = child.wait();
                                let _ = stdout_reader.join();
                                let _ = stderr_reader.join();
                                return Err(format!(
                                    "simulator console logs timed out after {}s",
                                    timeout.as_secs()
                                ));
                            }
                            Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                            Err(error) => {
                                Host::kill_process_group(&child);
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
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingBoundedCommand>()
                .try_insert(OperationState::Running);
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use vmux_ecs::OperationBundle;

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
        let deadline = Clock::real().now() + Duration::from_secs(10);
        loop {
            app.update();
            if let Some(outcome) = app.world().get::<BoundedCommandOutcome>(entity) {
                return outcome.0.clone();
            }
            assert!(Clock::real().now() < deadline, "bounded command timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn read_bytes_rejects_symlinks_and_fifos() {
        let dir = std::env::temp_dir().join(format!(
            "vmux-sim-media-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.bin");
        fs::write(&target, b"hello").unwrap();
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(vmux_path::BoundedFile::read_regular(&link, MAX_MEDIA_READ_BYTES).is_err());

        let fifo = dir.join("pipe.bin");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(vmux_path::BoundedFile::read_regular(&fifo, MAX_MEDIA_READ_BYTES).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_output_times_out_and_caps_stdout() {
        let started = Clock::real().now();
        let err = run_bounded_command(PendingBoundedCommand {
            program: "sh".to_string(),
            args: vec!["-c".to_string(), "sleep 30".to_string()],
            timeout: Duration::from_millis(150),
            max_stdout: 1024,
        })
        .unwrap_err();
        assert!(err.contains("timed out"));
        assert!(Clock::real().now().saturating_duration_since(started) < Duration::from_secs(5));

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
