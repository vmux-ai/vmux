use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::{Duration, SystemTime};

use bevy_ecs::prelude::Local;
use bevy_ecs::system::SystemParam;

use crate::WorkflowStatus;
use crate::platform::{Host, WorkflowPlatform};

const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

pub(super) type RunStepSpec = (String, String, Option<PathBuf>, Vec<(String, String)>, bool);

pub(super) type RunJobSpec = (String, Vec<String>, u32, Vec<RunStepSpec>);

pub(super) enum RunSignal {
    JobStatus(String, WorkflowStatus),
    StepStatus(String, usize, WorkflowStatus, Option<u64>),
    Log(String),
    Finished(WorkflowStatus),
}

#[derive(SystemParam)]
pub(super) struct WorkflowRunner<'s> {
    _scope: Local<'s, ()>,
}

impl WorkflowRunner<'_> {
    pub(super) fn spawn_dag_run(
        &self,
        root: PathBuf,
        jobs: Vec<RunJobSpec>,
        cancel: Arc<AtomicBool>,
        tx: mpsc::Sender<RunSignal>,
        waker: Option<Waker>,
    ) {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                let executor = StageExecutor {
                    root,
                    cancel,
                    tx,
                    waker,
                };
                let final_status = executor.execute_stages(&jobs);
                executor.send_signal(RunSignal::Finished(final_status));
            })
            .detach();
    }

    #[allow(clippy::too_many_arguments)]
    fn run_step_process(
        root: &Path,
        job_id: &str,
        script: &str,
        workdir: Option<&Path>,
        step_env: &[(String, String)],
        cancel: &Arc<AtomicBool>,
        tx: &mpsc::Sender<RunSignal>,
        waker: Option<&Waker>,
    ) -> Result<(), String> {
        let cwd = match workdir {
            Some(rel) if rel.is_absolute() => rel.to_path_buf(),
            Some(rel) => root.join(rel),
            None => root.to_path_buf(),
        };
        let mut cmd = Command::new("sh");
        cmd.args(["-e", "-c", script])
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in step_env {
            cmd.env(k, v);
        }
        Host::configure_process_group(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        thread::scope(|scope| {
            let out_handle = stdout.map(|stream| {
                let pump = LogPump {
                    job_id: job_id.to_owned(),
                    tx: tx.clone(),
                    waker: waker.cloned(),
                };
                scope.spawn(move || pump.drain(stream))
            });
            let err_handle = stderr.map(|stream| {
                let pump = LogPump {
                    job_id: job_id.to_owned(),
                    tx: tx.clone(),
                    waker: waker.cloned(),
                };
                scope.spawn(move || pump.drain(stream))
            });
            let result = loop {
                if cancel.load(Ordering::Acquire) {
                    Host::kill_process_tree(&mut child);
                    let _ = child.wait();
                    break Err("Canceled".into());
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        Host::kill_process_tree(&mut child);
                        if status.success() {
                            break Ok(());
                        }
                        break Err(format!("exited with {}", status.code().unwrap_or(1)));
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(25)),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        Host::kill_process_tree(&mut child);
                        let _ = child.wait();
                        break Err(e.to_string());
                    }
                }
            };
            if let Some(h) = out_handle {
                let _ = h.join();
            }
            if let Some(h) = err_handle {
                let _ = h.join();
            }
            result
        })
    }
}

struct LogPump {
    job_id: String,
    tx: mpsc::Sender<RunSignal>,
    waker: Option<Waker>,
}

impl LogPump {
    fn drain<R: Read>(&self, stream: R) {
        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        while Read::by_ref(&mut reader)
            .take(MAX_LOG_LINE_BYTES as u64)
            .read_until(b'\n', &mut buf)
            .unwrap_or(0)
            > 0
        {
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            let line = String::from_utf8_lossy(&buf);
            if self
                .tx
                .send(RunSignal::Log(format!("[{}] {line}", self.job_id)))
                .is_ok()
                && let Some(waker) = self.waker.as_ref()
            {
                waker.wake_by_ref();
            }
            buf.clear();
        }
    }
}

struct StageExecutor {
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<RunSignal>,
    waker: Option<Waker>,
}

impl StageExecutor {
    fn send_signal(&self, signal: RunSignal) {
        if self.tx.send(signal).is_ok()
            && let Some(waker) = self.waker.as_ref()
        {
            waker.wake_by_ref();
        }
    }

    fn execute_stages(&self, jobs: &[RunJobSpec]) -> WorkflowStatus {
        let mut by_stage: BTreeMap<u32, Vec<&RunJobSpec>> = BTreeMap::new();
        for job in jobs {
            by_stage.entry(job.2).or_default().push(job);
        }
        let mut results: HashMap<String, WorkflowStatus> = HashMap::new();
        let mut any_failed = false;
        for (_, stage_jobs) in by_stage {
            if self.cancel.load(Ordering::Acquire) {
                for job in stage_jobs {
                    self.send_signal(RunSignal::JobStatus(
                        job.0.clone(),
                        WorkflowStatus::Canceled,
                    ));
                }
                continue;
            }
            let mut runnable = Vec::new();
            for job in stage_jobs {
                let blocked = job
                    .1
                    .iter()
                    .any(|dep| results.get(dep) != Some(&WorkflowStatus::Succeeded));
                if blocked {
                    results.insert(job.0.clone(), WorkflowStatus::Skipped);
                    self.send_signal(RunSignal::JobStatus(job.0.clone(), WorkflowStatus::Skipped));
                } else {
                    runnable.push(job);
                }
            }
            let stage_outcomes: Vec<(String, WorkflowStatus)> = thread::scope(|scope| {
                let mut handles = Vec::with_capacity(runnable.len());
                for job in runnable {
                    let job_id = job.0.clone();
                    let tracked_id = job_id.clone();
                    let steps = &job.3;
                    let runner = JobExecutor {
                        root: self.root.clone(),
                        cancel: Arc::clone(&self.cancel),
                        tx: self.tx.clone(),
                        waker: self.waker.clone(),
                    };
                    handles.push((
                        tracked_id,
                        scope.spawn(move || {
                            let st = runner.execute_job(&job_id, steps);
                            (job_id, st)
                        }),
                    ));
                }
                handles
                    .into_iter()
                    .map(|(job_id, h)| {
                        h.join().unwrap_or_else(|_| {
                            self.send_signal(RunSignal::JobStatus(
                                job_id.clone(),
                                WorkflowStatus::Failed,
                            ));
                            (job_id, WorkflowStatus::Failed)
                        })
                    })
                    .collect()
            });
            for (job_id, st) in stage_outcomes {
                if st == WorkflowStatus::Failed {
                    any_failed = true;
                }
                results.insert(job_id, st);
            }
        }
        if self.cancel.load(Ordering::Acquire) {
            WorkflowStatus::Canceled
        } else if any_failed {
            WorkflowStatus::Failed
        } else {
            WorkflowStatus::Succeeded
        }
    }
}

struct JobExecutor {
    root: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: mpsc::Sender<RunSignal>,
    waker: Option<Waker>,
}

impl JobExecutor {
    fn send_signal(&self, signal: RunSignal) {
        if self.tx.send(signal).is_ok()
            && let Some(waker) = self.waker.as_ref()
        {
            waker.wake_by_ref();
        }
    }

    fn execute_job(&self, job_id: &str, steps: &[RunStepSpec]) -> WorkflowStatus {
        let emit = |signal| self.send_signal(signal);
        emit(RunSignal::JobStatus(
            job_id.to_owned(),
            WorkflowStatus::Running,
        ));
        for (idx, (step_name, script, workdir, step_env, continue_on_error)) in
            steps.iter().enumerate()
        {
            if self.cancel.load(Ordering::Acquire) {
                emit(RunSignal::JobStatus(
                    job_id.to_owned(),
                    WorkflowStatus::Canceled,
                ));
                return WorkflowStatus::Canceled;
            }
            emit(RunSignal::StepStatus(
                job_id.to_owned(),
                idx,
                WorkflowStatus::Running,
                None,
            ));
            emit(RunSignal::Log(format!("[{job_id}] ▸ {step_name}")));
            let started = SystemTime::now();
            let outcome = WorkflowRunner::run_step_process(
                &self.root,
                job_id,
                script,
                workdir.as_deref(),
                step_env,
                &self.cancel,
                &self.tx,
                self.waker.as_ref(),
            );
            let elapsed_ms = SystemTime::now()
                .duration_since(started)
                .map_or(0, |d| d.as_millis() as u64);
            match outcome {
                Ok(()) => emit(RunSignal::StepStatus(
                    job_id.to_owned(),
                    idx,
                    WorkflowStatus::Succeeded,
                    Some(elapsed_ms),
                )),
                Err(msg) if *continue_on_error && !self.cancel.load(Ordering::Acquire) => {
                    emit(RunSignal::Log(format!(
                        "[{job_id}] ! {step_name} failed (continue-on-error): {msg}"
                    )));
                    emit(RunSignal::StepStatus(
                        job_id.to_owned(),
                        idx,
                        WorkflowStatus::Succeeded,
                        Some(elapsed_ms),
                    ));
                }
                Err(msg) => {
                    let status = if self.cancel.load(Ordering::Acquire) {
                        WorkflowStatus::Canceled
                    } else {
                        WorkflowStatus::Failed
                    };
                    emit(RunSignal::Log(format!("[{job_id}] ✗ {step_name}: {msg}")));
                    emit(RunSignal::StepStatus(
                        job_id.to_owned(),
                        idx,
                        status,
                        Some(elapsed_ms),
                    ));
                    emit(RunSignal::JobStatus(job_id.to_owned(), status));
                    return status;
                }
            }
        }
        emit(RunSignal::JobStatus(
            job_id.to_owned(),
            WorkflowStatus::Succeeded,
        ));
        WorkflowStatus::Succeeded
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::AtomicUsize;
    use std::task::Wake;
    use std::time::Instant;

    use super::*;
    use crate::host::files::WorkflowFiles;

    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    fn launch_for_test(
        root: PathBuf,
        jobs: Vec<RunJobSpec>,
        cancel: Arc<AtomicBool>,
        tx: mpsc::Sender<RunSignal>,
        waker: Option<Waker>,
    ) {
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                let executor = StageExecutor {
                    root,
                    cancel,
                    tx,
                    waker,
                };
                let final_status = executor.execute_stages(&jobs);
                executor.send_signal(RunSignal::Finished(final_status));
            })
            .detach();
    }

    #[test]
    fn spawn_dag_run_drains_pipes_and_wakes_on_signals() {
        let dir = tempfile::tempdir().unwrap();
        let counter = Arc::new(CountWake(AtomicUsize::new(0)));
        let waker = Waker::from(Arc::clone(&counter));
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let jobs = vec![(
            "build".to_string(),
            Vec::new(),
            0,
            vec![(
                "Emit".to_string(),
                "echo out-line; echo err-line >&2".to_string(),
                None,
                Vec::new(),
                false,
            )],
        )];

        launch_for_test(dir.path().to_path_buf(), jobs, cancel, tx, Some(waker));

        let mut logs = Vec::new();
        let mut finished = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(RunSignal::Log(line)) => logs.push(line),
                Ok(RunSignal::Finished(status)) => {
                    finished = Some(status);
                    break;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert_eq!(finished, Some(WorkflowStatus::Succeeded));
        assert!(logs.iter().any(|line| line.contains("out-line")));
        assert!(logs.iter().any(|line| line.contains("err-line")));
        assert!(counter.0.load(Ordering::Acquire) > 0);
    }

    #[test]
    fn canceled_continue_on_error_step_reports_canceled_not_succeeded() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let jobs = vec![(
            "slow".to_string(),
            Vec::new(),
            0,
            vec![(
                "Sleep".to_string(),
                "sleep 5".to_string(),
                None,
                Vec::new(),
                true,
            )],
        )];

        launch_for_test(dir.path().to_path_buf(), jobs, cancel, tx, None);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut step_statuses = Vec::new();
        let mut finished = None;
        let mut cancel_sent = false;
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(RunSignal::StepStatus(_, _, status, _)) => {
                    step_statuses.push(status);
                    if status == WorkflowStatus::Running && !cancel_sent {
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
        assert_eq!(finished, Some(WorkflowStatus::Canceled));
        assert!(step_statuses.contains(&WorkflowStatus::Canceled));
        assert!(!step_statuses.contains(&WorkflowStatus::Succeeded));
    }

    #[cfg(unix)]
    #[test]
    fn cancel_terminates_grandchild_processes_promptly() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let jobs = vec![(
            "slow".to_string(),
            Vec::new(),
            0,
            vec![(
                "Sleep".to_string(),
                "sleep 30; echo done".to_string(),
                None,
                Vec::new(),
                false,
            )],
        )];

        launch_for_test(dir.path().to_path_buf(), jobs, cancel, tx, None);
        let mut cancel_started = None;
        let mut finished = None;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(RunSignal::StepStatus(_, _, WorkflowStatus::Running, _))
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
        assert_eq!(finished, Some(WorkflowStatus::Canceled));
        let elapsed = cancel_started.expect("step started").elapsed();
        assert!(
            elapsed < Duration::from_secs(2),
            "cancellation waited too long for grandchild process: {elapsed:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_and_read_yaml_reject_symlinks_and_fifos_and_step_reaps_background_descendant() {
        let dir = tempfile::tempdir().unwrap();
        let wf_dir = dir.path().join(".vmux/workflows");
        fs::create_dir_all(&wf_dir).unwrap();
        let fifo = wf_dir.join("pipe.yml");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let outside = dir.path().join("outside.yml");
        fs::write(&outside, "name: secret\n").unwrap();
        let link = wf_dir.join("link.yml");
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        assert!(WorkflowFiles::list_in_root(dir.path()).is_empty());
        assert!(WorkflowFiles::read_regular_yaml(&fifo).is_err());
        assert!(WorkflowFiles::read_regular_yaml(&link).is_err());

        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let jobs = vec![(
            "bg".to_string(),
            Vec::new(),
            0,
            vec![(
                "Bg".to_string(),
                "sleep 30 & echo done".to_string(),
                None,
                Vec::new(),
                false,
            )],
        )];
        let started = Instant::now();
        launch_for_test(dir.path().to_path_buf(), jobs, cancel, tx, None);
        let mut finished = None;
        while started.elapsed() < Duration::from_secs(5) {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(RunSignal::Finished(status)) => {
                    finished = Some(status);
                    break;
                }
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        assert_eq!(finished, Some(WorkflowStatus::Succeeded));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn pump_stream_logs_bounds_newline_free_chunks() {
        let (tx, rx) = mpsc::channel();
        let payload = vec![b'a'; MAX_LOG_LINE_BYTES * 2 + 123];
        let pump = LogPump {
            job_id: "job".to_string(),
            tx,
            waker: None,
        };
        pump.drain(std::io::Cursor::new(payload));
        drop(pump);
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
