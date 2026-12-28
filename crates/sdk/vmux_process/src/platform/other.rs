use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use tokio::sync::oneshot;
use vmux_job::CancelToken;

use super::{
    CapturedPtyOutput, DrainedPtyReader, FinalizedPtyCommandEnv, JoinedPtyReader, NuConfigPaths,
    NuDefaultConfigBase, PidLivenessProbe, ProcessGroupKilled, PtyCommandBase, PtyCommandRequest,
    PtyReaderDrainRequest, PtyReaderDrained, PtyReaderSpawnRequest, SentProcessSignal,
    SpawnedPtyReader,
};
use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::signal::{ProcessLiveness, ProcessSignalError, SignalDelivery, SignalKind};

const CAPTURE_MAX_BYTES: usize = 1024 * 1024;
const CAPTURE_POLL_ATTEMPTS: usize = 1000;
const READ_DRAIN_ATTEMPTS: usize = 40;

impl From<u32> for PidLivenessProbe {
    fn from(pid: u32) -> Self {
        if pid <= 1 {
            Self(ProcessLiveness::InvalidPid)
        } else {
            Self(ProcessLiveness::Unsupported)
        }
    }
}

impl TryFrom<(u32, bool, SignalKind)> for SentProcessSignal {
    type Error = ProcessSignalError;

    fn try_from(
        (pid, _process_group, _signal): (u32, bool, SignalKind),
    ) -> Result<Self, Self::Error> {
        if pid <= 1 {
            Err(ProcessSignalError::InvalidPid(pid))
        } else {
            Err(ProcessSignalError::Unsupported { pid })
        }
    }
}

impl From<u32> for ProcessGroupKilled {
    fn from(_pid: u32) -> Self {
        Self(())
    }
}

impl TryFrom<PtyReaderSpawnRequest<'_>> for SpawnedPtyReader {
    type Error = String;

    fn try_from(request: PtyReaderSpawnRequest<'_>) -> Result<Self, Self::Error> {
        let mut reader = request.reader;
        let pty_tx = request.pty_tx;
        let wake_tx = request.wake_tx;
        let send_delay = request.send_delay;
        let handle = request.runtime.spawn_blocking(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if !send_delay.is_zero() {
                            thread::sleep(send_delay);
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
        Ok(Self(((), handle)))
    }
}

impl From<(Option<&(dyn MasterPty + Send)>, &())> for PtyReaderDrained {
    fn from(_: (Option<&(dyn MasterPty + Send)>, &())) -> Self {
        Self(true)
    }
}

impl From<PtyReaderDrainRequest<'_>> for DrainedPtyReader {
    fn from(request: PtyReaderDrainRequest<'_>) -> Self {
        request.pty_rx.close();
        drop(request.master.take());
        let _ = JoinedPtyReader::from(request.reader_thread);
        Self(())
    }
}

impl TryFrom<&PtyCommandRequest<'_>> for PtyCommandBase {
    type Error = String;

    fn try_from(request: &PtyCommandRequest<'_>) -> Result<Self, Self::Error> {
        let mut cmd = CommandBuilder::new(request.command);
        cmd.args(request.args);
        if !request.cwd.is_empty() {
            let cwd_path = Path::new(request.cwd);
            if !cwd_path.is_dir() {
                return Err(format!("cwd is not a directory: {}", request.cwd));
            }
            cmd.cwd(cwd_path);
        }
        Ok(Self(cmd))
    }
}

impl From<(&mut CommandBuilder, &str)> for FinalizedPtyCommandEnv {
    fn from(_: (&mut CommandBuilder, &str)) -> Self {
        Self(())
    }
}

impl From<(&str, &[String], &CancelToken)> for CapturedPtyOutput {
    fn from((shell, args, _cancel): (&str, &[String], &CancelToken)) -> Self {
        let Ok(pair) = NativePtySystem::default().openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        }) else {
            return Self(None);
        };
        let Ok(reader) = pair.master.try_clone_reader() else {
            return Self(None);
        };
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
        let Ok(mut child) = pair.slave.spawn_command(cmd) else {
            return Self(None);
        };
        drop(pair.slave);
        let (tx, mut rx) = oneshot::channel();
        if thread::Builder::new()
            .name("vmux-pty-capture".to_string())
            .spawn(move || {
                let mut reader = reader.take(CAPTURE_MAX_BYTES as u64 + 1);
                let mut buf = Vec::new();
                let _ = reader.read_to_end(&mut buf);
                let _ = tx.send(buf);
            })
            .is_err()
        {
            return Self(None);
        }
        let mut exited = false;
        for _ in 0..CAPTURE_POLL_ATTEMPTS {
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        drop(pair.master);
        if !exited {
            return Self(None);
        }
        let mut bytes = None;
        for _ in 0..READ_DRAIN_ATTEMPTS {
            match rx.try_recv() {
                Ok(data) => {
                    bytes = Some(data);
                    break;
                }
                Err(oneshot::error::TryRecvError::Closed) => return Self(None),
                Err(oneshot::error::TryRecvError::Empty) => {
                    thread::sleep(Duration::from_millis(5));
                }
            }
        }
        let Some(bytes) = bytes else {
            return Self(None);
        };
        if bytes.len() > CAPTURE_MAX_BYTES {
            return Self(None);
        }
        Self(Some(bytes))
    }
}

impl From<(&str, &CancelToken)> for NuConfigPaths {
    fn from((shell, _cancel): (&str, &CancelToken)) -> Self {
        let Ok(output) = Command::new(shell)
            .args(["-c", "[$nu.env-path $nu.config-path] | to text"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Self(None);
        };
        if !output.status.success() {
            return Self(None);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let (Some(env_path), Some(config_path)) = (lines.next(), lines.next()) else {
            return Self(None);
        };
        Self(Some((env_path.to_string(), config_path.to_string())))
    }
}

impl From<&Path> for NuDefaultConfigBase {
    fn from(home: &Path) -> Self {
        Self(home.join(".config"))
    }
}
