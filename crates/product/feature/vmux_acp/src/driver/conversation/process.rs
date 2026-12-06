use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};

use crate::driver::fs::ExternalFsIo;
use crate::host::external::PROVIDER_READ_LIMIT;

pub(crate) struct Files;

impl Files {
    pub(crate) fn locate(
        root: &Path,
        sid: &str,
        metadata: bool,
    ) -> Result<Option<PathBuf>, String> {
        if !Self::valid_id(sid) {
            return Err("invalid session history identifier".into());
        }
        let directories = match ExternalFsIo::read_dir(root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        for entry in directories.take(10_000) {
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_dir()
            {
                continue;
            }
            let directory = entry.path();
            if metadata {
                let meta = directory.join("meta.json");
                if !ExternalFsIo::symlink_metadata(&meta)
                    .is_ok_and(|meta| meta.file_type().is_file())
                {
                    continue;
                }
                let file = ExternalFsIo::open(&meta).map_err(|error| error.to_string())?;
                let value: serde_json::Value = match serde_json::from_reader(file.take(1024 * 1024))
                {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if value.get("session_id").and_then(serde_json::Value::as_str) != Some(sid) {
                    continue;
                }
            }
            let file = directory.join(if metadata {
                "messages.jsonl".into()
            } else {
                format!("{sid}.jsonl")
            });
            if ExternalFsIo::symlink_metadata(&file).is_ok_and(|meta| meta.file_type().is_file()) {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    pub(crate) fn valid_id(sid: &str) -> bool {
        !sid.is_empty()
            && sid.len() <= 256
            && !sid.contains(['/', '\\'])
            && !matches!(sid, "." | "..")
            && !sid.chars().any(char::is_control)
    }
}

pub(crate) struct ProcessReader {
    child: Child,
    input: ChildStdin,
    output: Receiver<Result<serde_json::Value, String>>,
}

impl ProcessReader {
    pub(crate) fn spawn(program: &Path, args: &[&str]) -> Result<Self, String> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let input = child.stdin.take().ok_or("history reader has no input")?;
        let stdout = child.stdout.take().ok_or("history reader has no output")?;
        let (sender, output) = unbounded();
        let process = Self {
            child,
            input,
            output,
        };
        let handle = match tokio::runtime::Handle::try_current() {
            Ok(handle) => handle,
            Err(_) => {
                static RUNTIME: OnceLock<vmux_ecs::TokioRuntime> = OnceLock::new();
                RUNTIME
                    .get_or_init(vmux_ecs::TokioRuntime::new)
                    .handle()
                    .clone()
            }
        };
        handle.spawn_blocking(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                let read = Read::by_ref(&mut reader)
                    .take(PROVIDER_READ_LIMIT as u64)
                    .read_line(&mut line);
                let result = match read {
                    Ok(0) => break,
                    Ok(_) if line.ends_with('\n') => {
                        serde_json::from_str(&line).map_err(|error| error.to_string())
                    }
                    Ok(_) => Err("history reader response exceeds the limit".into()),
                    Err(error) => Err(error.to_string()),
                };
                if sender.send(result).is_err() {
                    break;
                }
            }
        });
        Ok(process)
    }
}

pub(crate) struct ProcessResponse;

impl ProcessResponse {
    pub(crate) fn read(
        process: &mut ProcessReader,
        request: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        serde_json::to_writer(&mut process.input, &request).map_err(|error| error.to_string())?;
        process
            .input
            .write_all(b"\n")
            .map_err(|error| error.to_string())?;
        process.input.flush().map_err(|error| error.to_string())?;
        let value = process
            .output
            .recv_timeout(Duration::from_secs(10))
            .map_err(|error| error.to_string())??;
        if let Some(error) = value.get("error").and_then(serde_json::Value::as_str) {
            return Err(error.into());
        }
        Ok(value)
    }
}

impl Drop for ProcessReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
