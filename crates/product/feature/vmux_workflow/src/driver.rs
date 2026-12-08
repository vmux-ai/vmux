use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::Instant;

use crate::WorkflowStatus;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

#[cfg(unix)]
const SIGKILL: i32 = 9;

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

pub(crate) type RunStepSpec = (String, String, Option<PathBuf>, Vec<(String, String)>, bool);

pub(crate) type RunJobSpec = (String, Vec<String>, u32, Vec<RunStepSpec>);

pub(crate) enum RunSignal {
    JobStatus(String, WorkflowStatus),
    StepStatus(String, usize, WorkflowStatus, Option<u64>),
    Log(String),
    Finished(WorkflowStatus),
}

pub(crate) struct WorkflowIo {
    root: PathBuf,
}

impl WorkflowIo {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub(crate) fn default_root() -> PathBuf {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    pub(crate) fn list_yaml_files(&self) -> Vec<(String, PathBuf)> {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [
            self.root.join(".vmux/workflows"),
            self.root.join(".github/workflows"),
        ] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths {
                if !fs::metadata(&path).is_ok_and(|meta| meta.is_file()) {
                    continue;
                }
                let is_yaml = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml")
                });
                if !is_yaml {
                    continue;
                }
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    by_id.entry(stem.to_owned()).or_insert(path);
                }
            }
        }
        by_id.into_iter().collect()
    }

    pub(crate) fn read_yaml(&self, path: &Path) -> Result<String, String> {
        let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        fs::read_to_string(path).map_err(|e| e.to_string())
    }

    fn send_signal(&self, tx: &mpsc::Sender<RunSignal>, waker: Option<&Waker>, signal: RunSignal) {
        if tx.send(signal).is_ok()
            && let Some(waker) = waker
        {
            waker.wake_by_ref();
        }
    }

    pub(crate) fn spawn_dag_run(
        &self,
        jobs: Vec<RunJobSpec>,
        cancel: Arc<AtomicBool>,
        tx: mpsc::Sender<RunSignal>,
        waker: Option<Waker>,
    ) {
        let io = Self::new(self.root.clone());
        bevy::tasks::IoTaskPool::get_or_init(bevy::tasks::TaskPool::new)
            .spawn(async move {
                let final_status = io.execute_stages(&jobs, &cancel, &tx, waker.as_ref());
                io.send_signal(&tx, waker.as_ref(), RunSignal::Finished(final_status));
            })
            .detach();
    }

    fn execute_stages(
        &self,
        jobs: &[RunJobSpec],
        cancel: &Arc<AtomicBool>,
        tx: &mpsc::Sender<RunSignal>,
        waker: Option<&Waker>,
    ) -> WorkflowStatus {
        let mut by_stage: BTreeMap<u32, Vec<&RunJobSpec>> = BTreeMap::new();
        for job in jobs {
            by_stage.entry(job.2).or_default().push(job);
        }
        let mut results: HashMap<String, WorkflowStatus> = HashMap::new();
        let mut any_failed = false;
        for (_, stage_jobs) in by_stage {
            if cancel.load(Ordering::Acquire) {
                for job in stage_jobs {
                    self.send_signal(
                        tx,
                        waker,
                        RunSignal::JobStatus(job.0.clone(), WorkflowStatus::Canceled),
                    );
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
                    self.send_signal(
                        tx,
                        waker,
                        RunSignal::JobStatus(job.0.clone(), WorkflowStatus::Skipped),
                    );
                } else {
                    runnable.push(job);
                }
            }
            let stage_outcomes: Vec<(String, WorkflowStatus)> = thread::scope(|scope| {
                let mut handles = Vec::with_capacity(runnable.len());
                for job in runnable {
                    let job_id = job.0.clone();
                    let steps = &job.3;
                    let cancel_ref = Arc::clone(cancel);
                    let tx_clone = tx.clone();
                    let waker_clone = waker.cloned();
                    handles.push(scope.spawn(move || {
                        let st = self.execute_job(
                            &job_id,
                            steps,
                            &cancel_ref,
                            &tx_clone,
                            waker_clone.as_ref(),
                        );
                        (job_id, st)
                    }));
                }
                handles
                    .into_iter()
                    .map(|h| {
                        h.join()
                            .unwrap_or_else(|_| (String::new(), WorkflowStatus::Failed))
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
        if cancel.load(Ordering::Acquire) {
            WorkflowStatus::Canceled
        } else if any_failed {
            WorkflowStatus::Failed
        } else {
            WorkflowStatus::Succeeded
        }
    }

    fn execute_job(
        &self,
        job_id: &str,
        steps: &[RunStepSpec],
        cancel: &Arc<AtomicBool>,
        tx: &mpsc::Sender<RunSignal>,
        waker: Option<&Waker>,
    ) -> WorkflowStatus {
        let emit = |signal| self.send_signal(tx, waker, signal);
        emit(RunSignal::JobStatus(
            job_id.to_owned(),
            WorkflowStatus::Running,
        ));
        for (idx, (step_name, script, workdir, step_env, continue_on_error)) in
            steps.iter().enumerate()
        {
            if cancel.load(Ordering::Acquire) {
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
            let started = Instant::now();
            let outcome = self.run_step_process(
                job_id,
                script,
                workdir.as_deref(),
                step_env,
                cancel,
                tx,
                waker,
            );
            let elapsed_ms = started.elapsed().as_millis() as u64;
            match outcome {
                Ok(()) => emit(RunSignal::StepStatus(
                    job_id.to_owned(),
                    idx,
                    WorkflowStatus::Succeeded,
                    Some(elapsed_ms),
                )),
                Err(msg) if *continue_on_error && !cancel.load(Ordering::Acquire) => {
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
                    let status = if cancel.load(Ordering::Acquire) {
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

    #[allow(clippy::too_many_arguments)]
    fn run_step_process(
        &self,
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
            Some(rel) => self.root.join(rel),
            None => self.root.clone(),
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
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        thread::scope(|scope| {
            let out_handle = stdout.map(|stream| {
                let tx_out = tx.clone();
                let waker_out = waker.cloned();
                scope.spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let mut buf = Vec::new();
                    loop {
                        buf.clear();
                        match reader.read_until(b'\n', &mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                                    buf.pop();
                                }
                                let line = String::from_utf8_lossy(&buf);
                                self.send_signal(
                                    &tx_out,
                                    waker_out.as_ref(),
                                    RunSignal::Log(format!("[{job_id}] {line}")),
                                );
                            }
                        }
                    }
                })
            });
            let err_handle = stderr.map(|stream| {
                let tx_err = tx.clone();
                let waker_err = waker.cloned();
                scope.spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let mut buf = Vec::new();
                    loop {
                        buf.clear();
                        match reader.read_until(b'\n', &mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(_) => {
                                while matches!(buf.last(), Some(b'\n' | b'\r')) {
                                    buf.pop();
                                }
                                let line = String::from_utf8_lossy(&buf);
                                self.send_signal(
                                    &tx_err,
                                    waker_err.as_ref(),
                                    RunSignal::Log(format!("[{job_id}] {line}")),
                                );
                            }
                        }
                    }
                })
            });
            let result = loop {
                if cancel.load(Ordering::Acquire) {
                    Self::kill_process_tree(&mut child);
                    let _ = child.wait();
                    break Err("Canceled".into());
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        if status.success() {
                            break Ok(());
                        }
                        break Err(format!("exited with {}", status.code().unwrap_or(1)));
                    }
                    Ok(None) => thread::sleep(std::time::Duration::from_millis(25)),
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        Self::kill_process_tree(&mut child);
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

    fn kill_process_tree(child: &mut Child) {
        #[cfg(unix)]
        if let Ok(pid) = i32::try_from(child.id())
            && pid > 0
        {
            unsafe {
                kill(-pid, SIGKILL);
            }
        }
        let _ = child.kill();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::task::Wake;
    use std::time::Duration;

    use super::*;

    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    #[test]
    fn spawn_dag_run_drains_pipes_and_wakes_on_signals() {
        let dir = tempfile::tempdir().unwrap();
        let io = WorkflowIo::new(dir.path().to_path_buf());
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

        io.spawn_dag_run(jobs, cancel, tx, Some(waker));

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
        let io = WorkflowIo::new(dir.path().to_path_buf());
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

        io.spawn_dag_run(jobs, cancel, tx, None);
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
        let io = WorkflowIo::new(dir.path().to_path_buf());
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

        io.spawn_dag_run(jobs, cancel, tx, None);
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
}
