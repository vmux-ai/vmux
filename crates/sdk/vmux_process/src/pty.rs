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
use crate::shell_integration::{ShellInput, ShellIntegration};

#[derive(Component)]
pub(crate) struct ProcessPty(pub(crate) SyncCell<NativePty>);

#[derive(Clone)]
pub struct PtyInputWriter {
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    input_pending: Arc<AtomicBool>,
    shell_input: Arc<Mutex<ShellInput>>,
}

impl PtyInputWriter {
    pub(crate) fn new(writer: Box<dyn Write + Send>) -> Self {
        Self {
            writer: Arc::new(Mutex::new(writer)),
            input_pending: Arc::new(AtomicBool::new(false)),
            shell_input: Arc::default(),
        }
    }

    pub(crate) fn write_bytes(&self, data: &[u8]) {
        self.input_pending.store(true, Ordering::Release);
        if let Ok(mut writer) = self.writer.lock() {
            if let Ok(mut input) = self.shell_input.lock() {
                input.typed(data);
            }
            let _ = writer.write_all(data);
        }
    }

    pub(crate) fn write_raw(&self, bytes: &[u8]) {
        if let Ok(mut writer) = self.writer.lock() {
            let _ = writer.write_all(bytes);
        }
    }

    pub(crate) fn write_directory_command(
        &self,
        command: &str,
        pty_drained: bool,
    ) -> Result<(), ProcessRuntimeError> {
        let mut writer = self
            .writer
            .lock()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        let mut input = self
            .shell_input
            .lock()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        if !input.ready() || !pty_drained {
            return Err(ProcessRuntimeError::NotAtEmptyShellPrompt);
        }
        input.typed(command.as_bytes());
        writer
            .write_all(command.as_bytes())
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        writer
            .flush()
            .map_err(|error| ProcessRuntimeError::DirectoryWriteFailed(error.to_string()))?;
        Ok(())
    }

    pub(crate) fn notify_command_start(&self) {
        if let Ok(mut input) = self.shell_input.lock() {
            input.started();
        }
    }

    pub(crate) fn notify_command_end(&self) {
        if let Ok(mut input) = self.shell_input.lock() {
            input.finished();
        }
    }

    pub(crate) fn is_prompt_ready(&self) -> bool {
        self.shell_input.lock().is_ok_and(|input| input.ready())
    }

    pub(crate) fn take_keystroke(&self, got_data: bool) -> bool {
        got_data && self.input_pending.swap(false, Ordering::AcqRel)
    }

    #[cfg(test)]
    pub(crate) fn mark_input_pending(&self) {
        self.input_pending.store(true, Ordering::Release);
    }

    #[cfg(test)]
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

impl SpawnedPty {
    pub(crate) fn spawn(
        runtime: &TokioHandle,
        spec: PtySpawnSpec<'_>,
        wake_tx: mpsc::UnboundedSender<()>,
        reader_send_delay: Duration,
    ) -> Result<Self, String> {
        let PtySpawnSpec {
            command,
            mut args,
            cwd,
            mut env,
            cols,
            rows,
        } = spec;
        ShellIntegration(&ServicePaths::shell_integration_dir())
            .inject(command, &mut args, &mut env);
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
        let writer = PtyInputWriter::new(Box::new(
            pair.master
                .take_writer()
                .map_err(|e| format!("failed to take PTY writer: {e}"))?,
        ));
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
