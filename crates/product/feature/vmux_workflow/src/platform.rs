use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::task::Waker;
use std::thread;
use std::time::Duration;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

use crate::host::runner::RunSignal;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

const MAX_WORKFLOW_BYTES: u64 = 1024 * 1024;
const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

pub(crate) trait WorkflowPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);
    fn configure_process_group(cmd: &mut Command);
    fn kill_process_tree(child: &mut Child);

    fn list_yaml_files(root: &Path) -> Vec<(String, PathBuf)> {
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
        by_id.into_iter().collect()
    }

    fn read_yaml(path: &Path) -> Result<String, String> {
        let metadata = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(format!(
                "Workflow file must be a regular file: {}",
                path.display()
            ));
        }
        if metadata.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_regular_read_flags(&mut options);
        let file = options.open(path).map_err(|e| e.to_string())?;
        let opened = file.metadata().map_err(|e| e.to_string())?;
        if !opened.is_file() {
            return Err(format!(
                "Workflow file must be a regular file: {}",
                path.display()
            ));
        }
        if opened.len() > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(MAX_WORKFLOW_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_WORKFLOW_BYTES {
            return Err(format!("Workflow file exceeds 1 MiB: {}", path.display()));
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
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
        Self::configure_process_group(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| e.to_string())?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        thread::scope(|scope| {
            let out_handle = stdout.map(|stream| {
                let tx_out = tx.clone();
                let waker_out = waker.cloned();
                scope.spawn(move || {
                    Self::pump_stream_logs(stream, job_id, &tx_out, waker_out.as_ref())
                })
            });
            let err_handle = stderr.map(|stream| {
                let tx_err = tx.clone();
                let waker_err = waker.cloned();
                scope.spawn(move || {
                    Self::pump_stream_logs(stream, job_id, &tx_err, waker_err.as_ref())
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
                        Self::kill_process_tree(&mut child);
                        if status.success() {
                            break Ok(());
                        }
                        break Err(format!("exited with {}", status.code().unwrap_or(1)));
                    }
                    Ok(None) => thread::sleep(Duration::from_millis(25)),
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

    fn pump_stream_logs<R: Read>(
        stream: R,
        job_id: &str,
        tx: &mpsc::Sender<RunSignal>,
        waker: Option<&Waker>,
    ) {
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
    }
}
