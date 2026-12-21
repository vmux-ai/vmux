use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;

use super::ProcessPlatform;
use crate::driver::pty_reader::PtyReader;

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_MAX_BYTES: usize = 1024 * 1024;

pub(crate) struct Platform;

impl ProcessPlatform for Platform {
    type PtyReaderState = ();

    fn kill_process_group(_pid: u32) {}

    fn spawn_pty_reader(
        _id: ProcessId,
        _master: &(dyn MasterPty + Send),
        mut reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Self::PtyReaderState, JoinHandle<()>), String> {
        let handle = PtyReader::blocking_handle().spawn_blocking(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if !send_delay.is_zero() {
                            std::thread::sleep(send_delay);
                        }
                        if pty_tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                        let _ = wake_tx.send(());
                    }
                    Err(_) => break,
                }
            }
            let _ = wake_tx.send(());
        });
        Ok(((), handle))
    }

    fn is_pty_reader_drained(
        _master: Option<&(dyn MasterPty + Send)>,
        _state: &Self::PtyReaderState,
    ) -> bool {
        true
    }

    fn drain_pty_reader(
        _state: &mut Self::PtyReaderState,
        pty_rx: &mut mpsc::UnboundedReceiver<Vec<u8>>,
        master: &mut Option<Box<dyn MasterPty + Send>>,
        reader_thread: Option<JoinHandle<()>>,
    ) {
        pty_rx.close();
        drop(master.take());
        PtyReader::join(reader_thread);
    }

    fn build_pty_command_base(
        command: &str,
        args: &[String],
        cwd: &str,
        _env: &[(String, String)],
    ) -> Result<CommandBuilder, String> {
        let mut cmd = CommandBuilder::new(command);
        cmd.args(args);
        if !cwd.is_empty() {
            let cwd_path = Path::new(cwd);
            if !cwd_path.is_dir() {
                return Err(format!("cwd is not a directory: {cwd}"));
            }
            cmd.cwd(cwd_path);
        }
        Ok(cmd)
    }

    fn finalize_pty_command_env(_cmd: &mut CommandBuilder, _cwd: &str) {}

    fn capture_via_pty(shell: &str, args: &[String]) -> Option<Vec<u8>> {
        let pair = NativePtySystem::default()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .ok()?;
        let reader = pair.master.try_clone_reader().ok()?;
        let mut cmd = CommandBuilder::new(shell);
        cmd.args(args);
        for (key, value) in std::env::vars() {
            cmd.env(key, value);
        }
        cmd.env("TERM", "xterm-256color");
        if let Some(home) = std::env::var_os("HOME") {
            cmd.cwd(home);
        }
        let mut child = pair.slave.spawn_command(cmd).ok()?;
        drop(pair.slave);
        let (tx, mut rx) = oneshot::channel();
        PtyReader::blocking_handle().spawn_blocking(move || {
            let mut reader = reader.take(CAPTURE_MAX_BYTES as u64 + 1);
            let mut buf = Vec::new();
            let _ = reader.read_to_end(&mut buf);
            let _ = tx.send(buf);
        });
        let deadline = Instant::now() + CAPTURE_TIMEOUT;
        let mut exited = false;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        drop(pair.master);
        if !exited {
            return None;
        }
        let read_deadline = deadline.max(Instant::now() + Duration::from_millis(200));
        let bytes = loop {
            match rx.try_recv() {
                Ok(bytes) => break bytes,
                Err(oneshot::error::TryRecvError::Closed) => return None,
                Err(oneshot::error::TryRecvError::Empty) => {
                    if Instant::now() >= read_deadline {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        };
        if bytes.len() > CAPTURE_MAX_BYTES {
            return None;
        }
        Some(bytes)
    }

    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        let output = Command::new(shell)
            .args(["-c", "[$nu.env-path $nu.config-path] | to text"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Some((lines.next()?.to_string(), lines.next()?.to_string()))
    }
}
