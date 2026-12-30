use std::io::Write;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use portable_pty::MasterPty;
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_profile::ServicePaths;

use crate::platform::{
    BuiltPtyCommand, KilledPty, OpenedPtyPair, PlatformPtyReaderState, PtyCommandRequest,
    PtyReaderSpawnRequest, SpawnedPtyReader, TerminatedPtyChild,
};
use crate::runtime::ProcessRuntimeError;
use crate::shell_integration::{ShellInput, ShellInputApplied, ShellIntegration};

#[derive(Component)]
pub(crate) struct ProcessPty(pub(crate) SyncCell<NativePty>);

#[derive(Clone)]
pub struct PtyInputWriter {
    pub(crate) writer: Arc<Mutex<Box<dyn Write + Send>>>,
    pub(crate) input_pending: Arc<AtomicBool>,
    pub(crate) shell_input: Arc<Mutex<ShellInput>>,
}

impl From<Box<dyn Write + Send>> for PtyInputWriter {
    fn from(writer: Box<dyn Write + Send>) -> Self {
        Self {
            writer: Arc::new(Mutex::new(writer)),
            input_pending: Arc::new(AtomicBool::new(false)),
            shell_input: Arc::default(),
        }
    }
}

impl From<&PtyInputWriter> for bool {
    fn from(writer: &PtyInputWriter) -> Self {
        writer.shell_input.lock().is_ok_and(|input| input.ready)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PtyBytesWritten;

impl From<(&PtyInputWriter, &[u8])> for PtyBytesWritten {
    fn from((pty_writer, data): (&PtyInputWriter, &[u8])) -> Self {
        pty_writer.input_pending.store(true, Ordering::Release);
        if let Ok(mut writer) = pty_writer.writer.lock() {
            if let Ok(mut input) = pty_writer.shell_input.lock() {
                let _ = ShellInputApplied::from((&mut *input, data));
            }
            let _ = writer.write_all(data);
        }
        Self
    }
}

impl TryFrom<(&PtyInputWriter, &str, bool)> for PtyBytesWritten {
    type Error = ProcessRuntimeError;

    fn try_from(
        (pty_writer, command, pty_drained): (&PtyInputWriter, &str, bool),
    ) -> Result<Self, Self::Error> {
        let mut writer = pty_writer
            .writer
            .lock()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        let mut input = pty_writer
            .shell_input
            .lock()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        if !input.ready || !pty_drained {
            return Err(ProcessRuntimeError::NotAtEmptyShellPrompt);
        }
        let _ = ShellInputApplied::from((&mut *input, command.as_bytes()));
        writer
            .write_all(command.as_bytes())
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        writer
            .flush()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        Ok(Self)
    }
}

#[cfg(test)]
impl PtyInputWriter {
    pub(crate) fn mark_input_pending(&self) {
        self.input_pending.store(true, Ordering::Release);
    }

    pub(crate) fn is_input_pending(&self) -> bool {
        self.input_pending.load(Ordering::Acquire)
    }
}

pub(crate) struct SpawnedPty {
    pub(crate) pid: u32,
    pub(crate) writer: PtyInputWriter,
    pub(crate) pty: NativePty,
}

pub(crate) struct PtySpawnSpec<'a> {
    pub(crate) command: &'a str,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: &'a str,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl
    TryFrom<(
        &TokioHandle,
        PtySpawnSpec<'_>,
        mpsc::UnboundedSender<()>,
        Duration,
    )> for SpawnedPty
{
    type Error = String;

    fn try_from(
        (runtime, spec, wake_tx, reader_send_delay): (
            &TokioHandle,
            PtySpawnSpec<'_>,
            mpsc::UnboundedSender<()>,
            Duration,
        ),
    ) -> Result<Self, String> {
        let PtySpawnSpec {
            command,
            mut args,
            cwd,
            mut env,
            cols,
            rows,
        } = spec;
        let _ = ShellIntegration::from((
            ShellIntegration(&ServicePaths::shell_integration_dir()),
            command,
            &mut args,
            &mut env,
        ));
        let pair = OpenedPtyPair::try_from((cols, rows))?.0;
        let cmd = BuiltPtyCommand::try_from(PtyCommandRequest {
            command,
            args: &args,
            cwd,
            env: &env,
        })?
        .0;
        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|error| format!("failed to spawn shell: {error}"))?;
        let mut guard = SpawnedChildGuard(Some(child));
        let pid = guard
            .0
            .as_ref()
            .and_then(|child| child.process_id())
            .ok_or_else(|| "spawned PTY child has no PID".to_string())?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("failed to clone PTY reader: {e}"))?;
        let writer = PtyInputWriter::from(Box::new(
            pair.master
                .take_writer()
                .map_err(|e| format!("failed to take PTY writer: {e}"))?,
        ) as Box<dyn Write + Send>);
        drop(pair.slave);

        let (pty_tx, pty_rx) = mpsc::unbounded_channel();
        let (reader_state, reader_thread) = SpawnedPtyReader::try_from(PtyReaderSpawnRequest {
            runtime,
            master: pair.master.as_ref(),
            reader,
            pty_tx,
            wake_tx,
            send_delay: reader_send_delay,
        })?
        .0;

        let child = guard
            .0
            .take()
            .ok_or_else(|| "spawned PTY child missing".to_string())?;
        Ok(Self {
            pid,
            writer,
            pty: NativePty {
                master: Some(pair.master),
                child,
                pty_rx,
                reader_state,
                reader_thread: Some(reader_thread),
                exited: false,
            },
        })
    }
}

struct SpawnedChildGuard(Option<Box<dyn portable_pty::Child + Send + Sync>>);

impl Drop for SpawnedChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = TerminatedPtyChild::from(&mut *child);
        }
    }
}

pub(crate) struct NativePty {
    pub(crate) master: Option<Box<dyn MasterPty + Send>>,
    pub(crate) child: Box<dyn portable_pty::Child + Send + Sync>,
    pub(crate) pty_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    pub(crate) reader_state: PlatformPtyReaderState,
    pub(crate) reader_thread: Option<JoinHandle<()>>,
    pub(crate) exited: bool,
}

impl Drop for NativePty {
    fn drop(&mut self) {
        let _ = KilledPty::from(self);
    }
}
