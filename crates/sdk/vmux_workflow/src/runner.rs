use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::SystemTime;

#[cfg(feature = "host")]
use bevy_tasks::{IoTaskPool, TaskPool};

use crate::platform::{StepProcessRun, StepProcessSpec};
#[cfg(test)]
use crate::platform::{StreamLogPump, YamlFiles, YamlSource};
use crate::{JobSpec, RunStatus, StepSpec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunSignal {
    JobStatus(String, RunStatus),
    StepStatus(String, usize, RunStatus, Option<u64>),
    Log(String),
    Finished(RunStatus),
}

#[derive(Clone)]
struct RunChannel {
    tx: mpsc::Sender<RunSignal>,
    waker: Option<Waker>,
}

#[derive(Clone, Copy)]
struct SignalSent(());

impl From<(&RunChannel, RunSignal)> for SignalSent {
    fn from((channel, signal): (&RunChannel, RunSignal)) -> Self {
        if channel.tx.send(signal).is_ok()
            && let Some(waker) = channel.waker.as_ref()
        {
            waker.wake_by_ref();
        }
        Self(())
    }
}

pub struct StageRun {
    pub root: PathBuf,
    pub jobs: Vec<JobSpec>,
    pub cancel: Arc<AtomicBool>,
    pub tx: mpsc::Sender<RunSignal>,
    pub waker: Option<Waker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageExecution(pub RunStatus);

impl From<StageRun> for StageExecution {
    fn from(run: StageRun) -> Self {
        let channel = RunChannel {
            tx: run.tx,
            waker: run.waker,
        };
        let mut by_stage: BTreeMap<u32, Vec<&JobSpec>> = BTreeMap::new();
        for job in &run.jobs {
            by_stage.entry(job.stage).or_default().push(job);
        }
        let mut results: HashMap<String, RunStatus> = HashMap::new();
        let mut any_failed = false;
        for (_, stage_jobs) in by_stage {
            if run.cancel.load(Ordering::Acquire) {
                for job in stage_jobs {
                    let _ = SignalSent::from((
                        &channel,
                        RunSignal::JobStatus(job.id.clone(), RunStatus::Canceled),
                    ));
                }
                continue;
            }
            let mut runnable = Vec::new();
            for job in stage_jobs {
                let blocked = job
                    .needs
                    .iter()
                    .any(|dep| results.get(dep) != Some(&RunStatus::Succeeded));
                if blocked {
                    results.insert(job.id.clone(), RunStatus::Skipped);
                    let _ = SignalSent::from((
                        &channel,
                        RunSignal::JobStatus(job.id.clone(), RunStatus::Skipped),
                    ));
                } else {
                    runnable.push(job);
                }
            }
            let outcomes: Vec<(String, RunStatus)> = thread::scope(|scope| {
                let mut handles = Vec::with_capacity(runnable.len());
                for job in runnable {
                    let job_id = job.id.clone();
                    let tracked_id = job_id.clone();
                    let steps = job.steps.as_slice();
                    let job_run = JobRun {
                        root: run.root.clone(),
                        job_id: job_id.clone(),
                        steps,
                        cancel: Arc::clone(&run.cancel),
                        channel: channel.clone(),
                    };
                    handles.push((
                        tracked_id,
                        scope.spawn(move || (job_id, JobExecution::from(job_run).0)),
                    ));
                }
                handles
                    .into_iter()
                    .map(|(job_id, handle)| {
                        handle.join().unwrap_or_else(|_| {
                            let _ = SignalSent::from((
                                &channel,
                                RunSignal::JobStatus(job_id.clone(), RunStatus::Failed),
                            ));
                            (job_id, RunStatus::Failed)
                        })
                    })
                    .collect()
            });
            for (job_id, status) in outcomes {
                if status == RunStatus::Failed {
                    any_failed = true;
                }
                results.insert(job_id, status);
            }
        }
        let final_status = if run.cancel.load(Ordering::Acquire) {
            RunStatus::Canceled
        } else if any_failed {
            RunStatus::Failed
        } else {
            RunStatus::Succeeded
        };
        let _ = SignalSent::from((&channel, RunSignal::Finished(final_status)));
        Self(final_status)
    }
}

#[cfg(feature = "host")]
#[derive(Clone, Copy)]
pub(crate) struct StageDispatch(pub(crate) ());

#[cfg(feature = "host")]
impl From<StageRun> for StageDispatch {
    fn from(run: StageRun) -> Self {
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let _ = StageExecution::from(run);
            })
            .detach();
        Self(())
    }
}

struct JobRun<'a> {
    root: PathBuf,
    job_id: String,
    steps: &'a [StepSpec],
    cancel: Arc<AtomicBool>,
    channel: RunChannel,
}

struct JobExecution(RunStatus);

impl From<JobRun<'_>> for JobExecution {
    fn from(run: JobRun<'_>) -> Self {
        let emit = |signal| {
            let _ = SignalSent::from((&run.channel, signal));
        };
        emit(RunSignal::JobStatus(run.job_id.clone(), RunStatus::Running));
        for (idx, step) in run.steps.iter().enumerate() {
            if run.cancel.load(Ordering::Acquire) {
                emit(RunSignal::JobStatus(
                    run.job_id.clone(),
                    RunStatus::Canceled,
                ));
                return Self(RunStatus::Canceled);
            }
            emit(RunSignal::StepStatus(
                run.job_id.clone(),
                idx,
                RunStatus::Running,
                None,
            ));
            emit(RunSignal::Log(format!("[{}] ▸ {}", run.job_id, step.name)));
            let started = SystemTime::now();
            let outcome = StepProcessRun::try_from(StepProcessSpec {
                root: &run.root,
                job_id: &run.job_id,
                script: &step.script,
                workdir: step.workdir.as_deref(),
                step_env: &step.env,
                cancel: &run.cancel,
                tx: &run.channel.tx,
                waker: run.channel.waker.as_ref(),
            })
            .map(|res| res.0);
            let elapsed_ms = SystemTime::now()
                .duration_since(started)
                .map_or(0, |d| d.as_millis() as u64);
            match outcome {
                Ok(()) => emit(RunSignal::StepStatus(
                    run.job_id.clone(),
                    idx,
                    RunStatus::Succeeded,
                    Some(elapsed_ms),
                )),
                Err(msg) if step.continue_on_error && !run.cancel.load(Ordering::Acquire) => {
                    emit(RunSignal::Log(format!(
                        "[{}] ! {} failed (continue-on-error): {msg}",
                        run.job_id, step.name
                    )));
                    emit(RunSignal::StepStatus(
                        run.job_id.clone(),
                        idx,
                        RunStatus::Succeeded,
                        Some(elapsed_ms),
                    ));
                }
                Err(msg) => {
                    let status = if run.cancel.load(Ordering::Acquire) {
                        RunStatus::Canceled
                    } else {
                        RunStatus::Failed
                    };
                    emit(RunSignal::Log(format!(
                        "[{}] ✗ {}: {msg}",
                        run.job_id, step.name
                    )));
                    emit(RunSignal::StepStatus(
                        run.job_id.clone(),
                        idx,
                        status,
                        Some(elapsed_ms),
                    ));
                    emit(RunSignal::JobStatus(run.job_id.clone(), status));
                    return Self(status);
                }
            }
        }
        emit(RunSignal::JobStatus(
            run.job_id.clone(),
            RunStatus::Succeeded,
        ));
        Self(RunStatus::Succeeded)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    use std::io::Cursor;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use std::time::{Duration, Instant};

    use vmux_test::{TestJobWake, TestTempDir};

    use super::*;

    const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

    fn sample_job(id: &str, name: &str, script: &str, continue_on_error: bool) -> JobSpec {
        JobSpec {
            id: id.to_string(),
            needs: Vec::new(),
            stage: 0,
            steps: vec![StepSpec {
                name: name.to_string(),
                script: script.to_string(),
                workdir: None,
                env: Vec::new(),
                continue_on_error,
            }],
        }
    }

    #[test]
    fn headless_stage_execution_drains_pipes_and_wakes_on_signals() {
        let dir = TestTempDir::new("vmux-wf-drain").unwrap();
        let (wake, wakes) = TestJobWake::channel(64);
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let jobs = vec![sample_job(
            "build",
            "Emit",
            "echo out-line; echo err-line >&2",
            false,
        )];

        let status = StageExecution::from(StageRun {
            root: dir.path().to_path_buf(),
            jobs,
            cancel,
            tx,
            waker: Some(wake.0),
        })
        .0;

        let mut logs = Vec::new();
        let mut finished = None;
        while let Ok(signal) = rx.try_recv() {
            match signal {
                RunSignal::Log(line) => logs.push(line),
                RunSignal::Finished(st) => finished = Some(st),
                _ => {}
            }
        }
        assert_eq!(status, RunStatus::Succeeded);
        assert_eq!(finished, Some(RunStatus::Succeeded));
        assert!(logs.iter().any(|line| line.contains("out-line")));
        assert!(logs.iter().any(|line| line.contains("err-line")));
        assert!(wakes.try_recv().is_ok());
    }

    #[cfg(feature = "host")]
    #[test]
    fn canceled_continue_on_error_step_reports_canceled_not_succeeded() {
        let dir = TestTempDir::new("vmux-wf-cancel-continue").unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let jobs = vec![sample_job("slow", "Sleep", "sleep 5", true)];

        let _ = StageDispatch::from(StageRun {
            root: dir.path().to_path_buf(),
            jobs,
            cancel,
            tx,
            waker: None,
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut step_statuses = Vec::new();
        let mut finished = None;
        let mut cancel_sent = false;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(RunSignal::StepStatus(_, _, status, _)) => {
                    step_statuses.push(status);
                    if status == RunStatus::Running && !cancel_sent {
                        cancel_bg.store(true, Ordering::Release);
                        cancel_sent = true;
                    }
                }
                Ok(RunSignal::Finished(status)) => {
                    finished = Some(status);
                    break;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert_eq!(finished, Some(RunStatus::Canceled));
        assert!(step_statuses.contains(&RunStatus::Canceled));
        assert!(!step_statuses.contains(&RunStatus::Succeeded));
    }

    #[cfg(all(unix, feature = "host"))]
    #[test]
    fn cancel_terminates_grandchild_processes_promptly() {
        let dir = TestTempDir::new("vmux-wf-cancel-tree").unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let jobs = vec![sample_job("slow", "Sleep", "sleep 30; echo done", false)];

        let _ = StageDispatch::from(StageRun {
            root: dir.path().to_path_buf(),
            jobs,
            cancel,
            tx,
            waker: None,
        });
        let mut cancel_started = None;
        let mut finished = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(RunSignal::StepStatus(_, _, RunStatus::Running, _))
                    if cancel_started.is_none() =>
                {
                    thread::sleep(Duration::from_millis(100));
                    cancel_started = Some(Instant::now());
                    cancel_bg.store(true, Ordering::Release);
                }
                Ok(RunSignal::Finished(status)) => {
                    finished = Some(status);
                    break;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert_eq!(finished, Some(RunStatus::Canceled));
        let elapsed = cancel_started.expect("step started").elapsed();
        assert!(
            elapsed < Duration::from_secs(2),
            "cancellation waited too long for grandchild process: {elapsed:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_and_read_yaml_reject_symlinks_and_fifos_and_step_reaps_background_descendant() {
        let dir = TestTempDir::new("vmux-wf-symlink").unwrap();
        let wf_dir = dir.create_dir(".vmux/workflows").unwrap();
        let fifo = wf_dir.join("pipe.yml");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let outside = dir.write_file("outside.yml", "name: secret\n").unwrap();
        let link = wf_dir.join("link.yml");
        symlink(&outside, &link).unwrap();

        assert!(YamlFiles::from(dir.path()).0.is_empty());
        assert!(YamlSource::try_from(fifo.as_path()).is_err());
        assert!(YamlSource::try_from(link.as_path()).is_err());

        let (tx, _rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let jobs = vec![sample_job("bg", "Bg", "sleep 30 & echo done", false)];
        let started = Instant::now();
        let status = StageExecution::from(StageRun {
            root: dir.path().to_path_buf(),
            jobs,
            cancel,
            tx,
            waker: None,
        })
        .0;
        assert_eq!(status, RunStatus::Succeeded);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn pump_stream_logs_bounds_newline_free_chunks() {
        let (tx, rx) = mpsc::channel();
        let payload = vec![b'a'; MAX_LOG_LINE_BYTES * 2 + 123];
        let _ = StreamLogPump::from((Cursor::new(payload), "job", &tx, None));
        drop(tx);
        let logs: Vec<String> = rx
            .into_iter()
            .filter_map(|signal| match signal {
                RunSignal::Log(line) => Some(line),
                _ => None,
            })
            .collect();
        assert_eq!(logs.len(), 3);
        assert!(
            logs.iter()
                .all(|line| line.len() <= MAX_LOG_LINE_BYTES + 16)
        );
    }
}
