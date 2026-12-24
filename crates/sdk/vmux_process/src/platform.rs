use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtyPair, PtySize, PtySystem};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;
use vmux_ecs::time::Clock;
use vmux_job::CancelToken;

#[cfg(not(unix))]
pub(crate) use other::Platform;
#[cfg(unix)]
pub(crate) use unix::Platform;

use crate::LoginShellEnvironment;
use crate::signal::{ProcessLiveness, ProcessSignalError, SignalDelivery, SignalKind};

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

pub(crate) type PlatformPtyReaderState = <Platform as ProcessPlatform>::PtyReaderState;

pub(crate) trait ProcessPlatform {
    type PtyReaderState: Send;

    fn probe_pid(pid: u32) -> ProcessLiveness;

    fn send_signal(
        pid: u32,
        process_group: bool,
        signal: SignalKind,
    ) -> Result<SignalDelivery, ProcessSignalError>;

    fn kill_process_group(pid: u32);

    fn terminate_pty_child(child: &mut dyn portable_pty::Child) -> Option<i32> {
        if let Some(pid) = child.process_id() {
            Self::kill_process_group(pid);
        }
        let _ = child.kill();
        loop {
            match child.wait() {
                Ok(status) => return Some(status.exit_code() as i32),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            }
        }
    }

    fn kill_pty(pty: &mut crate::pty::NativePty) -> Option<i32>
    where
        Self: ProcessPlatform<PtyReaderState = PlatformPtyReaderState>,
    {
        let mut exit_code = None;
        if !pty.exited {
            exit_code = Self::terminate_pty_child(&mut *pty.child);
            pty.exited = true;
        }
        Self::drain_pty_reader(
            &mut pty.reader_state,
            &mut pty.pty_rx,
            &mut pty.master,
            pty.reader_thread.take(),
        );
        exit_code
    }

    fn resize_pty(pty: &crate::pty::NativePty, cols: u16, rows: u16) {
        if let Some(master) = &pty.master {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
    }

    fn spawn_pty_reader(
        runtime: &TokioHandle,
        id: ProcessId,
        master: &(dyn MasterPty + Send),
        reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Self::PtyReaderState, JoinHandle<()>), String>;

    fn is_pty_reader_drained(
        master: Option<&(dyn MasterPty + Send)>,
        state: &Self::PtyReaderState,
    ) -> bool;

    fn drain_pty_reader(
        state: &mut Self::PtyReaderState,
        pty_rx: &mut mpsc::UnboundedReceiver<Vec<u8>>,
        master: &mut Option<Box<dyn MasterPty + Send>>,
        reader_thread: Option<JoinHandle<()>>,
    );

    fn build_pty_command_base(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String>;

    fn finalize_pty_command_env(cmd: &mut CommandBuilder, cwd: &str);

    fn capture_via_pty(shell: &str, args: &[String], cancel: &CancelToken) -> Option<Vec<u8>>;

    fn nu_config_paths(shell: &str, cancel: &CancelToken) -> Option<(String, String)>;

    fn nu_default_config_base(home: &Path) -> PathBuf;

    fn join_pty_reader(handle: Option<JoinHandle<()>>) {
        let Some(handle) = handle else {
            return;
        };
        let clock = Clock::real();
        let deadline = clock.now() + Duration::from_secs(2);
        while !handle.is_finished() && clock.now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn schedule_wake(
        runtime: &TokioHandle,
        delay: Duration,
        tx: mpsc::UnboundedSender<()>,
        pending: Arc<AtomicBool>,
    ) {
        runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            pending.store(false, Ordering::Release);
            let _ = tx.send(());
        });
    }

    fn build_pty_command(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String> {
        let mut cmd = Self::build_pty_command_base(command, args, cwd, env)?;
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolated() {
            let _ = std::fs::create_dir_all(paths.tool_home());
        }
        LoginShellEnvironment::apply_pty_isolation(&mut cmd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("LC_CTYPE", "UTF-8");
        for (key, value) in env {
            cmd.env(key, value);
        }
        Self::finalize_pty_command_env(&mut cmd, cwd);
        Ok(cmd)
    }

    fn open_pty_pair(cols: u16, rows: u16) -> Result<PtyPair, String> {
        let pty_system = NativePtySystem::default();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let mut attempts = 0;
        loop {
            match pty_system.openpty(size) {
                Ok(pair) => return Ok(pair),
                Err(_) if attempts < 2 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("failed to open PTY: {error}")),
            }
        }
    }

    fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    fn path_exists(path: &Path) -> bool {
        std::fs::metadata(path).is_ok()
    }

    fn list_child_directories(
        root: PathBuf,
    ) -> impl std::future::Future<Output = Result<Vec<String>, String>> + Send {
        async move {
            let mut directories = Vec::new();
            if let Some(parent) = root.parent() {
                directories.push(parent.to_string_lossy().into_owned());
            }
            let mut entries = tokio::fs::read_dir(&root)
                .await
                .map_err(|error| error.to_string())?;
            while let Some(entry) = entries
                .next_entry()
                .await
                .map_err(|error| error.to_string())?
            {
                if directories.len() == 1024 {
                    break;
                }
                if entry
                    .metadata()
                    .await
                    .is_ok_and(|metadata| metadata.is_dir())
                {
                    directories.push(entry.path().to_string_lossy().into_owned());
                }
            }
            directories.sort();
            Ok(directories)
        }
    }
}
