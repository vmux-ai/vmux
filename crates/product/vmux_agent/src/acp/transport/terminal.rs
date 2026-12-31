use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, CreateTerminalResponse, KillTerminalRequest, KillTerminalResponse,
    ReleaseTerminalRequest, ReleaseTerminalResponse, TerminalExitStatus, TerminalId,
    TerminalOutputRequest, TerminalOutputResponse, WaitForTerminalExitRequest,
    WaitForTerminalExitResponse,
};
use tokio::runtime::Handle;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use vmux_api::protocol::ServiceMessage;
use vmux_ecs::ProcessId;
use vmux_process::{Launch, Update};

use super::protocol::AcpFsScope;
use super::sandbox::{SandboxFailure, SandboxWrapped, TerminalSandbox};
use super::shared::AcpShared;

const TERMINAL_COLS: u16 = 80;
const TERMINAL_ROWS: u16 = 24;

#[derive(Clone, Copy)]
pub(super) enum AcpTerminalExit {
    Pending,
    Exited(Option<i32>),
    Removed,
}

impl TryFrom<Option<Option<i32>>> for AcpTerminalExit {
    type Error = ();

    fn try_from(recorded: Option<Option<i32>>) -> Result<Self, Self::Error> {
        match recorded {
            None => Ok(Self::Removed),
            Some(None) => Err(()),
            Some(code) => Ok(Self::Exited(code)),
        }
    }
}

impl From<AcpTerminalExit> for Option<TerminalExitStatus> {
    fn from(exit: AcpTerminalExit) -> Self {
        let AcpTerminalExit::Exited(code) = exit else {
            return None;
        };
        let status = TerminalExitStatus::new();
        Some(match code {
            Some(code) => status.exit_code(code as u32),
            None => status,
        })
    }
}

pub(super) struct AcpTerminal {
    process_id: ProcessId,
    exit_rx: watch::Receiver<AcpTerminalExit>,
    output_byte_limit: Option<u64>,
}

pub(super) struct AcpTerminalSnapshot {
    process_id: ProcessId,
    exit: AcpTerminalExit,
    exit_rx: watch::Receiver<AcpTerminalExit>,
    output_byte_limit: Option<u64>,
}

impl TryFrom<&AcpTerminal> for AcpTerminalSnapshot {
    type Error = String;

    fn try_from(terminal: &AcpTerminal) -> Result<Self, Self::Error> {
        let exit = *terminal.exit_rx.borrow();
        if matches!(exit, AcpTerminalExit::Removed) {
            return Err("process no longer exists".into());
        }
        Ok(Self {
            process_id: terminal.process_id,
            exit,
            exit_rx: terminal.exit_rx.clone(),
            output_byte_limit: terminal.output_byte_limit,
        })
    }
}

impl TryFrom<(&AcpTerminals, &TerminalId)> for AcpTerminalSnapshot {
    type Error = String;

    fn try_from(
        (terminals, terminal_id): (&AcpTerminals, &TerminalId),
    ) -> Result<Self, Self::Error> {
        let key = terminal_id.0.to_string();
        let terminals = terminals.0.lock().unwrap_or_else(PoisonError::into_inner);
        let terminal = terminals
            .get(&key)
            .ok_or_else(|| format!("acp: unknown terminal {key}"))?;
        Self::try_from(terminal).map_err(|error| format!("acp: terminal {key} {error}"))
    }
}

impl TryFrom<(&AcpTerminals, &TerminalId)> for AcpTerminal {
    type Error = String;

    fn try_from(
        (terminals, terminal_id): (&AcpTerminals, &TerminalId),
    ) -> Result<Self, Self::Error> {
        let key = terminal_id.0.to_string();
        terminals
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&key)
            .ok_or_else(|| format!("acp: unknown terminal {key}"))
    }
}

#[derive(Default)]
pub(super) struct AcpTerminals(Mutex<HashMap<String, AcpTerminal>>);

impl From<&AcpTerminals> for Vec<ProcessId> {
    fn from(terminals: &AcpTerminals) -> Self {
        terminals
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .map(|(_, terminal)| terminal.process_id)
            .collect()
    }
}

#[cfg(test)]
impl AcpTerminals {
    pub(super) fn contains(&self, terminal_id: &str) -> bool {
        self.0.lock().unwrap().contains_key(terminal_id)
    }

    pub(super) fn remove(&self, terminal_id: &TerminalId) -> Result<AcpTerminal, String> {
        let key = terminal_id.0.to_string();
        self.0
            .lock()
            .unwrap()
            .remove(&key)
            .ok_or_else(|| format!("acp: unknown terminal {key}"))
    }
}

pub(super) struct TerminalCleanupGuard(pub(super) Arc<AcpShared>);

impl Drop for TerminalCleanupGuard {
    fn drop(&mut self) {
        let process_ids = Vec::<ProcessId>::from(&self.0.terminals);
        if process_ids.is_empty() {
            return;
        }
        let processes = self.0.processes.clone();
        if let Ok(handle) = Handle::try_current() {
            handle.spawn(async move {
                for process_id in process_ids {
                    let _ = processes.remove(process_id).await;
                }
            });
        }
    }
}

pub(super) struct AcpTerminalLauncher {
    shared: Arc<AcpShared>,
}

impl AcpTerminalLauncher {
    pub(super) fn new(shared: Arc<AcpShared>) -> Self {
        Self { shared }
    }

    pub(super) async fn create(
        &self,
        req: CreateTerminalRequest,
    ) -> Result<CreateTerminalResponse, String> {
        let CreateTerminalRequest {
            command,
            args,
            env,
            cwd,
            output_byte_limit,
            ..
        } = req;
        let env = self.shared.env.terminal_env(env);
        let session_cwd = self.shared.cwd();
        let cwd = cwd.unwrap_or_else(|| session_cwd.clone());
        if !cwd.is_absolute() {
            return Err(format!(
                "acp: terminal cwd must be absolute: {}",
                cwd.display()
            ));
        }
        if !cwd.is_dir() {
            return Err(format!(
                "acp: terminal cwd is not a directory: {}",
                cwd.display()
            ));
        }
        let cwd = AcpFsScope { cwd: session_cwd.clone() }.resolve(&cwd).ok_or_else(|| {
            format!(
                "acp: terminal cwd is outside session cwd: {}; select the project and wait for user approval first",
                cwd.display()
            )
        })?;
        let sandbox = TerminalSandbox::from(session_cwd.as_path());
        let wrapped = SandboxWrapped::try_from((&sandbox, command.clone(), args.clone()))
            .map_err(String::from)?;
        let cwd = cwd.to_string_lossy().into_owned();
        let created = self
            .shared
            .processes
            .create(Launch {
                id: ProcessId::default(),
                command: wrapped.command,
                args: wrapped.args,
                cwd: cwd.clone(),
                env,
                cols: TERMINAL_COLS,
                rows: TERMINAL_ROWS,
                keep_after_exit: true,
                history_limit: None,
            })
            .await
            .map_err(|error| error.to_string())?;
        let id = created.id;
        let exit_rx = watch::Receiver::from(TerminalExitWatcher {
            id,
            processes: self.shared.processes.clone(),
            exit_stream: created.updates,
        });
        let terminal_id = id.to_string();
        self.shared
            .terminals
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                terminal_id.clone(),
                AcpTerminal {
                    process_id: id,
                    exit_rx,
                    output_byte_limit,
                },
            );
        self.shared.emit(ServiceMessage::AcpTerminalCreated {
            sid: self.shared.sid.clone(),
            terminal_id: terminal_id.clone(),
            process_id: id,
            command,
            args,
            cwd: Some(cwd),
        });
        Ok(CreateTerminalResponse::new(TerminalId::new(terminal_id)))
    }
}

struct TerminalExitWatcher {
    id: ProcessId,
    processes: vmux_process::Runtime,
    exit_stream: broadcast::Receiver<Update>,
}

impl From<TerminalExitWatcher> for watch::Receiver<AcpTerminalExit> {
    fn from(mut watcher: TerminalExitWatcher) -> Self {
        let (exit_tx, exit_rx) = watch::channel(AcpTerminalExit::Pending);
        tokio::spawn(async move {
            loop {
                match watcher.exit_stream.recv().await {
                    Ok(Update::Exited { exit_code }) => {
                        let _ = exit_tx.send(AcpTerminalExit::Exited(exit_code));
                        break;
                    }
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => {
                        let recorded = watcher.processes.exit_code(watcher.id).await.ok();
                        if let Ok(exit) = AcpTerminalExit::try_from(recorded) {
                            let _ = exit_tx.send(exit);
                            break;
                        }
                    }
                    Err(RecvError::Closed) => {
                        let _ = exit_tx.send(AcpTerminalExit::Removed);
                        break;
                    }
                }
            }
        });
        exit_rx
    }
}

pub(super) struct AcpTerminalController {
    shared: Arc<AcpShared>,
}

impl AcpTerminalController {
    pub(super) fn new(shared: Arc<AcpShared>) -> Self {
        Self { shared }
    }

    pub(super) async fn release_all(&self) {
        for process_id in Vec::<ProcessId>::from(&self.shared.terminals) {
            let _ = self.shared.processes.remove(process_id).await;
        }
    }

    pub(super) async fn output(
        &self,
        req: TerminalOutputRequest,
    ) -> Result<TerminalOutputResponse, String> {
        let terminal = AcpTerminalSnapshot::try_from((&self.shared.terminals, &req.terminal_id))?;
        let output = self
            .shared
            .processes
            .transcript(terminal.process_id)
            .await
            .map_err(|_| {
                format!(
                    "acp: terminal {} process no longer exists",
                    req.terminal_id.0
                )
            })?;
        if let AcpTerminalExit::Exited(code) = terminal.exit
            && let Ok(SandboxFailure::ApplyFailed(detail)) =
                SandboxFailure::try_from((code, output.as_str()))
        {
            return Err(String::from(SandboxFailure::ApplyFailed(detail)));
        }
        let limit = terminal
            .output_byte_limit
            .map_or(usize::MAX, |n| usize::try_from(n).unwrap_or(usize::MAX));
        let truncated = output.len() > limit;
        let output = if truncated {
            let start = output.ceil_char_boundary(output.len().saturating_sub(limit));
            output.get(start..).unwrap_or_default().to_string()
        } else {
            output
        };
        let mut resp = TerminalOutputResponse::new(output, truncated);
        if let Some(status) = Option::<TerminalExitStatus>::from(terminal.exit) {
            resp = resp.exit_status(status);
        }
        Ok(resp)
    }

    pub(super) async fn wait_for_exit(
        &self,
        req: WaitForTerminalExitRequest,
    ) -> Result<WaitForTerminalExitResponse, String> {
        let key = req.terminal_id.0.to_string();
        let mut exit_rx =
            AcpTerminalSnapshot::try_from((&self.shared.terminals, &req.terminal_id))?.exit_rx;
        let code = loop {
            match *exit_rx.borrow() {
                AcpTerminalExit::Pending => {}
                AcpTerminalExit::Exited(code) => break code,
                AcpTerminalExit::Removed => {
                    return Err(format!("acp: terminal {key} process no longer exists"));
                }
            }
            if exit_rx.changed().await.is_err() {
                return Err(format!("acp: terminal {key} exit state closed"));
            }
        };
        let terminal = AcpTerminalSnapshot::try_from((&self.shared.terminals, &req.terminal_id))?;
        if let Ok(output) = self.shared.processes.transcript(terminal.process_id).await
            && let Ok(SandboxFailure::ApplyFailed(detail)) =
                SandboxFailure::try_from((code, output.as_str()))
        {
            return Err(format!("acp: sandbox failed to apply: {detail}"));
        }
        let status = Option::<TerminalExitStatus>::from(AcpTerminalExit::Exited(code))
            .unwrap_or_else(TerminalExitStatus::new);
        Ok(WaitForTerminalExitResponse::new(status))
    }

    pub(super) async fn kill(
        &self,
        req: KillTerminalRequest,
    ) -> Result<KillTerminalResponse, String> {
        let terminal = AcpTerminalSnapshot::try_from((&self.shared.terminals, &req.terminal_id))?;
        self.shared
            .processes
            .kill(terminal.process_id)
            .await
            .map_err(|error| error.to_string())?;
        Ok(KillTerminalResponse::new())
    }

    pub(super) async fn release(
        &self,
        req: ReleaseTerminalRequest,
    ) -> Result<ReleaseTerminalResponse, String> {
        let terminal = AcpTerminal::try_from((&self.shared.terminals, &req.terminal_id))?;
        self.shared
            .processes
            .remove(terminal.process_id)
            .await
            .map_err(|error| error.to_string())?;
        Ok(ReleaseTerminalResponse::new())
    }
}
