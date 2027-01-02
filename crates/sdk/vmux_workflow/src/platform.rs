use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use vmux_path::BoundedRegular;

use crate::WorkflowError;
use crate::runner::RunSignal;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;
const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub(crate) struct ProcessGroupConfig(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct ProcessGroupKill(pub(crate) ());

#[derive(Clone, Copy)]
struct KilledProcessTree(());

impl From<&mut Child> for KilledProcessTree {
    fn from(child: &mut Child) -> Self {
        let _ = ProcessGroupKill::from(child.id());
        let _ = child.kill();
        Self(())
    }
}

pub(crate) struct YamlFiles(pub(crate) Vec<(String, PathBuf)>);

impl From<&Path> for YamlFiles {
    fn from(root: &Path) -> Self {
        let mut by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
        for dir in [root.join(".vmux/workflows"), root.join(".github/workflows")] {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
            paths.sort();
            for path in paths {
                if !fs::symlink_metadata(&path)
                    .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_file())
                {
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
        Self(by_id.into_iter().collect())
    }
}

pub(crate) struct YamlSource(pub(crate) String);

impl TryFrom<&Path> for YamlSource {
    type Error = WorkflowError;

    fn try_from(path: &Path) -> Result<Self, WorkflowError> {
        String::try_from(BoundedRegular(path, MAX_WORKFLOW_BYTES))
            .map(Self)
            .map_err(|error| match error.kind() {
                ErrorKind::InvalidInput => WorkflowError::Io(format!(
                    "Workflow file must be a regular file: {}",
                    path.display()
                )),
                ErrorKind::InvalidData if error.to_string().contains("size limit") => {
                    WorkflowError::Io(format!("Workflow file exceeds 1 MiB: {}", path.display()))
                }
                _ => WorkflowError::Io(error.to_string()),
            })
    }
}

pub(crate) struct StepProcessSpec<'a> {
    pub(crate) root: &'a Path,
    pub(crate) job_id: &'a str,
    pub(crate) script: &'a str,
    pub(crate) workdir: Option<&'a Path>,
    pub(crate) step_env: &'a [(String, String)],
    pub(crate) cancel: &'a Arc<AtomicBool>,
    pub(crate) tx: &'a mpsc::Sender<RunSignal>,
    pub(crate) waker: Option<&'a Waker>,
}

#[derive(Clone, Copy)]
pub(crate) struct StepProcessRun(pub(crate) ());

impl TryFrom<StepProcessSpec<'_>> for StepProcessRun {
    type Error = String;

    fn try_from(spec: StepProcessSpec<'_>) -> Result<Self, String> {
        let cwd = match spec.workdir {
            Some(rel) if rel.is_absolute() => rel.to_path_buf(),
            Some(rel) => spec.root.join(rel),
            None => spec.root.to_path_buf(),
        };
        let mut cmd = Command::new("sh");
        cmd.args(["-e", "-c", spec.script])
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in spec.step_env {
            cmd.env(k, v);
        }
        let _ = ProcessGroupConfig::from(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        thread::scope(|scope| {
            let out_handle = stdout.map(|stream| {
                let tx_out = spec.tx.clone();
                let waker_out = spec.waker.cloned();
                scope.spawn(move || {
                    let _ = StreamLogPump::from((stream, spec.job_id, &tx_out, waker_out.as_ref()));
                })
            });
            let err_handle = stderr.map(|stream| {
                let tx_err = spec.tx.clone();
                let waker_err = spec.waker.cloned();
                scope.spawn(move || {
                    let _ = StreamLogPump::from((stream, spec.job_id, &tx_err, waker_err.as_ref()));
                })
            });
            let result = loop {
                if spec.cancel.load(Ordering::Acquire) {
                    let _ = KilledProcessTree::from(&mut child);
                    let _ = child.wait();
                    break Err("Canceled".into());
                }
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let _ = KilledProcessTree::from(&mut child);
                        if status.success() {
                            break Ok(Self(()));
                        }
                        break Err(format!("exited with {}", status.code().unwrap_or(1)));
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(25)),
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = KilledProcessTree::from(&mut child);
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

#[derive(Clone, Copy)]
pub(crate) struct StreamLogPump(pub(crate) ());

impl<R: Read> From<(R, &str, &mpsc::Sender<RunSignal>, Option<&Waker>)> for StreamLogPump {
    fn from(
        (stream, job_id, tx, waker): (R, &str, &mpsc::Sender<RunSignal>, Option<&Waker>),
    ) -> Self {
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
            if tx
                .send(RunSignal::Log(format!("[{job_id}] {line}")))
                .is_ok()
                && let Some(waker) = waker
            {
                waker.wake_by_ref();
            }
            buf.clear();
        }
        Self(())
    }
}
