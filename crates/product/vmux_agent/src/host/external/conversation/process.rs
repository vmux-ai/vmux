use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{Receiver, channel};

use bevy_tasks::{IoTaskPool, TaskPool};
#[cfg(test)]
use vmux_api::session::Message;
use vmux_contract::session::history::Received;
use vmux_path::BoundedRegular;

use crate::host::external::PROVIDER_READ_LIMIT;

pub(crate) struct ReadResult {
    pub path: Option<PathBuf>,
    pub history: Received,
    pub watch_paths: Vec<PathBuf>,
    pub cursor: u64,
    pub complete: bool,
}

#[cfg(test)]
impl ReadResult {
    pub(crate) fn messages(&self) -> Vec<Message> {
        let mut messages = Vec::with_capacity(self.history.entries.len());
        for (_, message) in &self.history.entries {
            messages.push(message.clone());
        }
        messages
    }
}

pub(crate) struct SessionFiles<'a> {
    pub(crate) root: &'a Path,
    pub(crate) sid: &'a str,
    pub(crate) metadata: bool,
}

impl TryFrom<SessionFiles<'_>> for Option<PathBuf> {
    type Error = String;

    fn try_from(files: SessionFiles<'_>) -> Result<Self, Self::Error> {
        if !bool::from(SessionFileId(files.sid)) {
            return Err("invalid session history identifier".into());
        }
        let directories = match files.root.read_dir() {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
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
            if files.metadata {
                let meta = directory.join("meta.json");
                if !meta
                    .symlink_metadata()
                    .is_ok_and(|meta| meta.file_type().is_file())
                {
                    continue;
                }
                let bytes = Vec::<u8>::try_from(BoundedRegular(meta.as_ref(), 1024 * 1024))
                    .map_err(|error| error.to_string())?;
                let value: serde_json::Value = match serde_json::from_slice(&bytes) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if value.get("session_id").and_then(serde_json::Value::as_str) != Some(files.sid) {
                    continue;
                }
            }
            let file = directory.join(if files.metadata {
                "messages.jsonl".into()
            } else {
                format!("{}.jsonl", files.sid)
            });
            if file
                .symlink_metadata()
                .is_ok_and(|meta| meta.file_type().is_file())
            {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }
}

pub(crate) struct SessionFileId<'a>(pub(crate) &'a str);

impl From<SessionFileId<'_>> for bool {
    fn from(id: SessionFileId<'_>) -> Self {
        let sid = id.0;
        !sid.is_empty()
            && sid.len() <= 256
            && !sid.contains(['/', '\\'])
            && !matches!(sid, "." | "..")
            && !sid.chars().any(char::is_control)
    }
}

pub(crate) struct ProcessReader {
    child: Child,
    pub(crate) input: ChildStdin,
    pub(crate) output: Receiver<Result<serde_json::Value, String>>,
}

impl TryFrom<Child> for ProcessReader {
    type Error = String;

    fn try_from(mut child: Child) -> Result<Self, Self::Error> {
        let input = child.stdin.take().ok_or("history reader has no input")?;
        let stdout = child.stdout.take().ok_or("history reader has no output")?;
        let (sender, output) = channel();
        let process = Self {
            child,
            input,
            output,
        };
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut buf = Vec::new();
                    let read = Read::by_ref(&mut reader)
                        .take(PROVIDER_READ_LIMIT as u64 + 1)
                        .read_until(b'\n', &mut buf);
                    match read {
                        Ok(0) => break,
                        Ok(_) if buf.len() > PROVIDER_READ_LIMIT => {
                            let _ = sender
                                .send(Err("history reader response exceeds the limit".into()));
                            break;
                        }
                        Ok(_) => {
                            let result =
                                serde_json::from_slice(&buf).map_err(|error| error.to_string());
                            if sender.send(result).is_err() {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = sender.send(Err(error.to_string()));
                            break;
                        }
                    }
                }
            })
            .detach();
        Ok(process)
    }
}

impl Drop for ProcessReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use super::*;

    #[test]
    fn process_reader_accepts_eof_json_without_newline_and_breaks_on_oversized_line() {
        let eof_child = Command::new("sh")
            .args(["-c", "printf '{\"ok\":true}'"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let eof_proc = ProcessReader::try_from(eof_child).unwrap();
        let val = eof_proc
            .output
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(val["ok"], serde_json::json!(true));

        let blocks = (PROVIDER_READ_LIMIT / 65536) + 2;
        let cmd = format!("dd if=/dev/zero bs=65536 count={blocks} 2>/dev/null; printf '\\n'");
        let big_child = Command::new("sh")
            .args(["-c", &cmd])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let big_proc = ProcessReader::try_from(big_child).unwrap();
        let err = big_proc
            .output
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .unwrap_err();
        assert!(err.contains("exceeds the limit"));
        assert!(
            big_proc
                .output
                .recv_timeout(Duration::from_secs(2))
                .is_err()
        );
    }
}
