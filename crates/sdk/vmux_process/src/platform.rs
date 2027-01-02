use std::fs;
use std::future::Future;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::Duration;

use portable_pty::{
    Child, CommandBuilder, MasterPty, NativePtySystem, PtyPair, PtySize, PtySystem,
};
use tokio::fs as tokio_fs;
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time;
use vmux_ecs::time::{Clock, Instant};
use vmux_profile::Paths;

#[cfg(unix)]
pub(crate) use unix::UnixPtyReaderState as PlatformPtyReaderState;

use crate::LoginShellEnvironment;
use crate::login_shell::IsolatedPty;
use crate::pty::NativePty;
use crate::signal::{Liveness, SignalDelivery};

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

#[cfg(not(unix))]
pub(crate) type PlatformPtyReaderState = ();

#[derive(Clone, Copy)]
pub(crate) struct PidLivenessProbe(pub(crate) Liveness);

#[derive(Clone, Copy)]
pub(crate) struct SentProcessSignal(pub(crate) SignalDelivery);

#[derive(Clone, Copy)]
pub(super) struct ProcessGroupKilled(pub(super) ());

#[derive(Clone, Copy)]
pub(crate) struct TerminatedPtyChild(pub(crate) Option<i32>);

impl From<&mut (dyn Child + Send + Sync)> for TerminatedPtyChild {
    fn from(child: &mut (dyn Child + Send + Sync)) -> Self {
        if let Some(pid) = child.process_id() {
            let _ = ProcessGroupKilled::from(pid);
        }
        let _ = child.kill();
        loop {
            match child.wait() {
                Ok(status) => return Self(Some(status.exit_code() as i32)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Self(None),
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct KilledPty(pub(crate) Option<i32>);

impl From<&mut NativePty> for KilledPty {
    fn from(pty: &mut NativePty) -> Self {
        let mut exit_code = None;
        if !pty.exited {
            exit_code = TerminatedPtyChild::from(&mut *pty.child).0;
            pty.exited = true;
        }
        let _ = DrainedPtyReader::from(PtyReaderDrainRequest {
            state: &mut pty.reader_state,
            pty_rx: &mut pty.pty_rx,
            master: &mut pty.master,
            reader_thread: pty.reader_thread.take(),
        });
        Self(exit_code)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ResizedPty(pub(crate) ());

impl From<(&NativePty, u16, u16)> for ResizedPty {
    fn from((pty, cols, rows): (&NativePty, u16, u16)) -> Self {
        if let Some(master) = &pty.master {
            let _ = master.resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            });
        }
        Self(())
    }
}

pub(crate) struct PtyReaderSpawnRequest<'a> {
    pub(crate) runtime: &'a TokioHandle,
    pub(crate) master: &'a (dyn MasterPty + Send),
    pub(crate) reader: Box<dyn Read + Send>,
    pub(crate) pty_tx: mpsc::UnboundedSender<Vec<u8>>,
    pub(crate) wake_tx: mpsc::UnboundedSender<()>,
    pub(crate) send_delay: Duration,
}

pub(crate) struct SpawnedPtyReader(pub(crate) (PlatformPtyReaderState, JoinHandle<()>));

#[derive(Clone, Copy)]
pub(crate) struct PtyReaderDrained(pub(crate) bool);

pub(crate) struct PtyReaderDrainRequest<'a> {
    pub(crate) state: &'a mut PlatformPtyReaderState,
    pub(crate) pty_rx: &'a mut mpsc::UnboundedReceiver<Vec<u8>>,
    pub(crate) master: &'a mut Option<Box<dyn MasterPty + Send>>,
    pub(crate) reader_thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy)]
pub(crate) struct DrainedPtyReader(pub(crate) ());

#[derive(Clone, Copy)]
pub(super) struct JoinedPtyReader(pub(super) ());

impl From<Option<JoinHandle<()>>> for JoinedPtyReader {
    fn from(handle: Option<JoinHandle<()>>) -> Self {
        let Some(handle) = handle else {
            return Self(());
        };
        let clock = Clock::default();
        let deadline = Instant::from(&*clock) + Duration::from_secs(2);
        while !handle.is_finished() && Instant::from(&*clock) < deadline {
            thread::sleep(Duration::from_millis(1));
        }
        Self(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScheduledWake(pub(crate) ());

impl
    From<(
        &TokioHandle,
        Duration,
        mpsc::UnboundedSender<()>,
        Arc<AtomicBool>,
    )> for ScheduledWake
{
    fn from(
        (runtime, delay, tx, pending): (
            &TokioHandle,
            Duration,
            mpsc::UnboundedSender<()>,
            Arc<AtomicBool>,
        ),
    ) -> Self {
        runtime.spawn(async move {
            time::sleep(delay).await;
            pending.store(false, Ordering::Release);
            let _ = tx.send(());
        });
        Self(())
    }
}

pub(crate) struct PtyCommandRequest<'a> {
    pub(crate) command: &'a str,
    pub(crate) args: &'a [String],
    pub(crate) cwd: &'a str,
    pub(crate) env: &'a [(String, String)],
}

pub(super) struct PtyCommandBase(pub(super) CommandBuilder);

#[derive(Clone, Copy)]
pub(super) struct FinalizedPtyCommandEnv(pub(super) ());

pub(crate) struct BuiltPtyCommand(pub(crate) CommandBuilder);

impl TryFrom<PtyCommandRequest<'_>> for BuiltPtyCommand {
    type Error = String;

    fn try_from(request: PtyCommandRequest<'_>) -> Result<Self, Self::Error> {
        let mut cmd = PtyCommandBase::try_from(&request)?.0;
        let paths = Paths::current();
        if vmux_profile::PathsIsolated::from(&paths).0 {
            let _ = fs::create_dir_all(vmux_profile::ToolHome::from(&paths).0);
            let _ = usize::from(IsolatedPty(
                &mut cmd,
                LoginShellEnvironment::default().entries,
            ));
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("LC_CTYPE", "UTF-8");
        for (key, value) in request.env {
            cmd.env(key, value);
        }
        let _ = FinalizedPtyCommandEnv::from((&mut cmd, request.cwd));
        Ok(Self(cmd))
    }
}

pub(crate) struct OpenedPtyPair(pub(crate) PtyPair);

impl TryFrom<(u16, u16)> for OpenedPtyPair {
    type Error = String;

    fn try_from((cols, rows): (u16, u16)) -> Result<Self, Self::Error> {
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
                Ok(pair) => return Ok(Self(pair)),
                Err(_) if attempts < 2 => {
                    attempts += 1;
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("failed to open PTY: {error}")),
            }
        }
    }
}

pub(crate) struct CapturedPtyOutput(pub(crate) Option<Vec<u8>>);

pub(crate) struct NuConfigPaths(pub(crate) Option<(String, String)>);

pub(crate) struct NuDefaultConfigBase(pub(crate) PathBuf);

#[derive(Clone, Copy)]
pub(crate) struct CreatedDirectory(pub(crate) ());

impl TryFrom<&Path> for CreatedDirectory {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::create_dir_all(path)?;
        Ok(Self(()))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ExistingPath(pub(crate) bool);

impl From<&Path> for ExistingPath {
    fn from(path: &Path) -> Self {
        Self(fs::metadata(path).is_ok())
    }
}

pub(crate) struct ChildDirectoriesFuture(
    pub(crate) Pin<Box<dyn Future<Output = Result<Vec<String>, String>> + Send>>,
);

impl From<PathBuf> for ChildDirectoriesFuture {
    fn from(root: PathBuf) -> Self {
        Self(Box::pin(async move {
            let mut directories = Vec::new();
            if let Some(parent) = root.parent() {
                directories.push(parent.to_string_lossy().into_owned());
            }
            let mut entries = tokio_fs::read_dir(&root)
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
        }))
    }
}
