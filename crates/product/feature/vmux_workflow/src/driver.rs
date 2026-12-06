use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Instant;

use crate::WorkflowStatus;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;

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

    pub(crate) fn spawn_dag_run(
        &self,
        jobs: Vec<RunJobSpec>,
        cancel: Arc<AtomicBool>,
        tx: mpsc::Sender<RunSignal>,
    ) {
        let io = Self::new(self.root.clone());
        bevy::tasks::IoTaskPool::get_or_init(bevy::tasks::TaskPool::new)
            .spawn(async move {
                let final_status = io.execute_stages(&jobs, &cancel, &tx);
                let _ = tx.send(RunSignal::Finished(final_status));
            })
            .detach();
    }

    fn execute_stages(
        &self,
        jobs: &[RunJobSpec],
        cancel: &Arc<AtomicBool>,
        tx: &mpsc::Sender<RunSignal>,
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
                    let _ = tx.send(RunSignal::JobStatus(
                        job.0.clone(),
                        WorkflowStatus::Canceled,
                    ));
                }
                return WorkflowStatus::Canceled;
            }
            let mut runnable = Vec::new();
            for job in stage_jobs {
                let blocked = job
                    .1
                    .iter()
                    .any(|dep| results.get(dep) != Some(&WorkflowStatus::Succeeded));
                if blocked {
                    results.insert(job.0.clone(), WorkflowStatus::Skipped);
                    let _ = tx.send(RunSignal::JobStatus(job.0.clone(), WorkflowStatus::Skipped));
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
                    handles.push(scope.spawn(move || {
                        let st = self.execute_job(&job_id, steps, &cancel_ref, &tx_clone);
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
    ) -> WorkflowStatus {
        let _ = tx.send(RunSignal::JobStatus(
            job_id.to_owned(),
            WorkflowStatus::Running,
        ));
        for (idx, (step_name, script, workdir, step_env, continue_on_error)) in
            steps.iter().enumerate()
        {
            if cancel.load(Ordering::Acquire) {
                let _ = tx.send(RunSignal::JobStatus(
                    job_id.to_owned(),
                    WorkflowStatus::Canceled,
                ));
                return WorkflowStatus::Canceled;
            }
            let _ = tx.send(RunSignal::StepStatus(
                job_id.to_owned(),
                idx,
                WorkflowStatus::Running,
                None,
            ));
            let _ = tx.send(RunSignal::Log(format!("[{job_id}] ▸ {step_name}")));
            let started = Instant::now();
            let outcome =
                self.run_step_process(job_id, script, workdir.as_deref(), step_env, cancel, tx);
            let elapsed_ms = started.elapsed().as_millis() as u64;
            match outcome {
                Ok(()) => {
                    let _ = tx.send(RunSignal::StepStatus(
                        job_id.to_owned(),
                        idx,
                        WorkflowStatus::Succeeded,
                        Some(elapsed_ms),
                    ));
                }
                Err(msg) if *continue_on_error => {
                    let _ = tx.send(RunSignal::Log(format!(
                        "[{job_id}] ! {step_name} failed (continue-on-error): {msg}"
                    )));
                    let _ = tx.send(RunSignal::StepStatus(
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
                    let _ = tx.send(RunSignal::Log(format!("[{job_id}] ✗ {step_name}: {msg}")));
                    let _ = tx.send(RunSignal::StepStatus(
                        job_id.to_owned(),
                        idx,
                        status,
                        Some(elapsed_ms),
                    ));
                    let _ = tx.send(RunSignal::JobStatus(job_id.to_owned(), status));
                    return status;
                }
            }
        }
        let _ = tx.send(RunSignal::JobStatus(
            job_id.to_owned(),
            WorkflowStatus::Succeeded,
        ));
        WorkflowStatus::Succeeded
    }

    fn run_step_process(
        &self,
        job_id: &str,
        script: &str,
        workdir: Option<&Path>,
        step_env: &[(String, String)],
        cancel: &Arc<AtomicBool>,
        tx: &mpsc::Sender<RunSignal>,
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
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let tx_out = tx.clone();
        let tag_out = job_id.to_owned();
        let pool = bevy::tasks::IoTaskPool::get_or_init(bevy::tasks::TaskPool::new);
        let out_handle = stdout.map(|stream| {
            pool.spawn(async move {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let _ = tx_out.send(RunSignal::Log(format!("[{tag_out}] {line}")));
                }
            })
        });
        let tx_err = tx.clone();
        let tag_err = job_id.to_owned();
        let err_handle = stderr.map(|stream| {
            pool.spawn(async move {
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let _ = tx_err.send(RunSignal::Log(format!("[{tag_err}] {line}")));
                }
            })
        });
        loop {
            if cancel.load(Ordering::Acquire) {
                let _ = child.kill();
                let _ = child.wait();
                if let Some(h) = out_handle {
                    bevy::tasks::block_on(h);
                }
                if let Some(h) = err_handle {
                    bevy::tasks::block_on(h);
                }
                return Err("Canceled".into());
            }
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => {
                    if let Some(h) = out_handle {
                        bevy::tasks::block_on(h);
                    }
                    if let Some(h) = err_handle {
                        bevy::tasks::block_on(h);
                    }
                    if status.success() {
                        return Ok(());
                    }
                    return Err(format!("exited with {}", status.code().unwrap_or(1)));
                }
                None => thread::sleep(std::time::Duration::from_millis(25)),
            }
        }
    }
}
