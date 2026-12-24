use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;

use super::ProcessPlatform;
use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::signal::{ProcessLiveness, ProcessSignalError, SignalDelivery, SignalKind};

const CAPTURE_MAX_BYTES: usize = 1024 * 1024;
const CAPTURE_POLL_ATTEMPTS: usize = 1000;
const READ_DRAIN_ATTEMPTS: usize = 40;

pub(crate) struct Platform;

impl ProcessPlatform for Platform {
    type PtyReaderState = ();

    fn probe_pid(pid: u32) -> ProcessLiveness {
        if pid <= 1 {
            ProcessLiveness::InvalidPid
        } else {
            ProcessLiveness::Unsupported
        }
    }

    fn send_signal(
        pid: u32,
        _process_group: bool,
        _signal: SignalKind,
    ) -> Result<SignalDelivery, ProcessSignalError> {
        if pid <= 1 {
            Err(ProcessSignalError::InvalidPid(pid))
        } else {
            Err(ProcessSignalError::Unsupported { pid })
        }
    }

    fn kill_process_group(_pid: u32) {}

    fn spawn_pty_reader(
        runtime: &TokioHandle,
        _id: ProcessId,
        _master: &(dyn MasterPty + Send),
        mut reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Self::PtyReaderState, JoinHandle<()>), String> {
        let handle = runtime.spawn_blocking(move || {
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
        Self::join_pty_reader(reader_thread);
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

    fn capture_via_pty(
        shell: &str,
        args: &[String],
        _cancel: &vmux_job::CancelToken,
    ) -> Option<Vec<u8>> {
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
        let env = ProcessEnvConfig::from(CurrentProcessEnv);
        for (key, value) in env.vars {
            cmd.env(key, value);
        }
        cmd.env("TERM", "xterm-256color");
        if let Some(home) = env.home {
            cmd.cwd(home);
        }
        let mut child = pair.slave.spawn_command(cmd).ok()?;
        drop(pair.slave);
        let (tx, mut rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("vmux-pty-capture".to_string())
            .spawn(move || {
                let mut reader = reader.take(CAPTURE_MAX_BYTES as u64 + 1);
                let mut buf = Vec::new();
                let _ = reader.read_to_end(&mut buf);
                let _ = tx.send(buf);
            })
            .ok()?;
        let mut exited = false;
        for _ in 0..CAPTURE_POLL_ATTEMPTS {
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
        let mut bytes = None;
        for _ in 0..READ_DRAIN_ATTEMPTS {
            match rx.try_recv() {
                Ok(data) => {
                    bytes = Some(data);
                    break;
                }
                Err(oneshot::error::TryRecvError::Closed) => return None,
                Err(oneshot::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
        let bytes = bytes?;
        if bytes.len() > CAPTURE_MAX_BYTES {
            return None;
        }
        Some(bytes)
    }

    fn nu_config_paths(shell: &str, _cancel: &vmux_job::CancelToken) -> Option<(String, String)> {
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

    fn nu_default_config_base(home: &Path) -> PathBuf {
        home.join(".config")
    }
}
