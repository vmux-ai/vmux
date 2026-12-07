use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, CreateTerminalResponse, KillTerminalRequest, KillTerminalResponse,
    ReleaseTerminalRequest, ReleaseTerminalResponse, TerminalExitStatus, TerminalId,
    TerminalOutputRequest, TerminalOutputResponse, WaitForTerminalExitRequest,
    WaitForTerminalExitResponse,
};
use tokio::sync::{broadcast, watch};
use vmux_api::protocol::ServiceMessage;
use vmux_ecs::ProcessId;
use vmux_process::{ProcessLaunch, ProcessUpdate};

use super::AcpDriver;
use super::protocol::AcpFsScope;
use super::sandbox::{SandboxFailure, TerminalSandbox};
use super::shared::AcpShared;

#[derive(Clone, Copy)]
pub(super) enum AcpTerminalExit {
    Pending,
    Exited(Option<i32>),
    Removed,
}

impl AcpTerminalExit {
    pub(super) fn recovered(recorded: Option<Option<i32>>) -> Option<Self> {
        match recorded {
            None => Some(Self::Removed),
            Some(None) => None,
            Some(code) => Some(Self::Exited(code)),
        }
    }

    pub(super) fn status(code: Option<i32>) -> TerminalExitStatus {
        let status = TerminalExitStatus::new();
        match code {
            Some(code) => status.exit_code(code as u32),
            None => status,
        }
    }
}

pub(super) struct AcpTerminal {
    process_id: ProcessId,
    exit_rx: watch::Receiver<AcpTerminalExit>,
    output_byte_limit: Option<u64>,
}

impl AcpTerminal {
    fn snapshot(&self) -> Result<AcpTerminalSnapshot, String> {
        let exit = *self.exit_rx.borrow();
        if matches!(exit, AcpTerminalExit::Removed) {
            return Err("process no longer exists".into());
        }
        Ok(AcpTerminalSnapshot {
            process_id: self.process_id,
            exit,
            output_byte_limit: self.output_byte_limit,
        })
    }
}

pub(super) struct AcpTerminalSnapshot {
    process_id: ProcessId,
    exit: AcpTerminalExit,
    output_byte_limit: Option<u64>,
}

impl AcpTerminalSnapshot {
    fn truncate(&self, output: String) -> (String, bool) {
        let Some(limit) = self.output_byte_limit else {
            return (output, false);
        };
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        if output.len() <= limit {
            return (output, false);
        }
        let mut start = output.len().saturating_sub(limit);
        while !output.is_char_boundary(start) {
            start += 1;
        }
        (output[start..].to_string(), true)
    }
}

#[derive(Default)]
pub(super) struct AcpTerminals(Mutex<HashMap<String, AcpTerminal>>);

impl AcpTerminals {
    fn insert(&self, id: String, terminal: AcpTerminal) {
        self.0.lock().unwrap().insert(id, terminal);
    }

    fn snapshot(&self, terminal_id: &TerminalId) -> Result<AcpTerminalSnapshot, String> {
        let key = terminal_id.0.to_string();
        let terminals = self.0.lock().unwrap();
        let terminal = terminals
            .get(&key)
            .ok_or_else(|| format!("acp: unknown terminal {key}"))?;
        terminal
            .snapshot()
            .map_err(|error| format!("acp: terminal {key} {error}"))
    }

    fn exit_receiver(
        &self,
        terminal_id: &TerminalId,
    ) -> Result<watch::Receiver<AcpTerminalExit>, String> {
        let key = terminal_id.0.to_string();
        self.0
            .lock()
            .unwrap()
            .get(&key)
            .map(|terminal| terminal.exit_rx.clone())
            .ok_or_else(|| format!("acp: unknown terminal {key}"))
    }

    pub(super) fn remove(&self, terminal_id: &TerminalId) -> Result<AcpTerminal, String> {
        let key = terminal_id.0.to_string();
        self.0
            .lock()
            .unwrap()
            .remove(&key)
            .ok_or_else(|| format!("acp: unknown terminal {key}"))
    }

    pub(super) fn drain_process_ids(&self) -> Vec<ProcessId> {
        self.0
            .lock()
            .unwrap()
            .drain()
            .map(|(_, terminal)| terminal.process_id)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn contains(&self, terminal_id: &str) -> bool {
        self.0.lock().unwrap().contains_key(terminal_id)
    }
}

pub(super) struct TerminalCleanupGuard(pub(super) Arc<AcpShared>);

impl Drop for TerminalCleanupGuard {
    fn drop(&mut self) {
        let process_ids = self.0.terminals.drain_process_ids();
        if process_ids.is_empty() {
            return;
        }
        let processes = self.0.processes.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for process_id in process_ids {
                    let _ = processes.remove(process_id).await;
                }
            });
        }
    }
}

impl AcpDriver {
    pub(super) async fn release_all_terminals(shared: &AcpShared) {
        for process_id in shared.terminals.drain_process_ids() {
            let _ = shared.processes.remove(process_id).await;
        }
    }

    pub(super) async fn create_terminal(
        shared: &AcpShared,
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
        let env = shared.terminal_env(env);
        let session_cwd = shared.cwd();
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
        let cwd = AcpFsScope {
            cwd: session_cwd.clone(),
        }
        .resolve(&cwd)
        .ok_or_else(|| {
            format!(
                "acp: terminal cwd is outside session cwd: {}; select the project and wait for user approval first",
                cwd.display()
            )
        })?;
        let wrapped = TerminalSandbox::from_env(&session_cwd, &env)
            .wrap(command.clone(), args.clone())
            .map_err(SandboxFailure::into_message)?;
        let cwd = cwd.to_string_lossy().into_owned();
        let created = shared
            .processes
            .create(ProcessLaunch {
                id: ProcessId::new(),
                command: wrapped.command,
                args: wrapped.args,
                cwd: cwd.clone(),
                env,
                cols: AcpDriver::TERMINAL_COLS,
                rows: AcpDriver::TERMINAL_ROWS,
                keep_after_exit: true,
            })
            .await?;
        let id = created.id;
        let mut exit_stream = created.updates;

        let (exit_tx, exit_rx) = watch::channel(AcpTerminalExit::Pending);
        let processes = shared.processes.clone();
        tokio::spawn(async move {
            loop {
                match exit_stream.recv().await {
                    Ok(ProcessUpdate::Exited { exit_code }) => {
                        let _ = exit_tx.send(AcpTerminalExit::Exited(exit_code));
                        break;
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        let recorded = processes.exit_code(id).await.ok();
                        if let Some(exit) = AcpTerminalExit::recovered(recorded) {
                            let _ = exit_tx.send(exit);
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        let _ = exit_tx.send(AcpTerminalExit::Removed);
                        break;
                    }
                }
            }
        });

        let terminal_id = id.to_string();
        shared.terminals.insert(
            terminal_id.clone(),
            AcpTerminal {
                process_id: id,
                exit_rx,
                output_byte_limit,
            },
        );
        shared.emit(ServiceMessage::AcpTerminalCreated {
            sid: shared.sid.clone(),
            terminal_id: terminal_id.clone(),
            process_id: id,
            command,
            args,
            cwd: Some(cwd),
        });
        Ok(CreateTerminalResponse::new(TerminalId::new(terminal_id)))
    }

    pub(super) async fn terminal_output(
        &self,
        shared: &AcpShared,
        req: TerminalOutputRequest,
    ) -> Result<TerminalOutputResponse, String> {
        let terminal = shared.terminals.snapshot(&req.terminal_id)?;
        let output = shared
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
            && let Some(SandboxFailure::ApplyFailed(detail)) =
                SandboxFailure::classify_exit(code, &output)
        {
            return Err(SandboxFailure::ApplyFailed(detail).into_message());
        }
        let (output, truncated) = terminal.truncate(output);
        let mut resp = TerminalOutputResponse::new(output, truncated);
        if let AcpTerminalExit::Exited(code) = terminal.exit {
            resp = resp.exit_status(AcpTerminalExit::status(code));
        }
        Ok(resp)
    }

    pub(super) async fn wait_for_terminal_exit(
        &self,
        shared: &AcpShared,
        req: WaitForTerminalExitRequest,
    ) -> Result<WaitForTerminalExitResponse, String> {
        let key = req.terminal_id.0.to_string();
        let mut exit_rx = shared.terminals.exit_receiver(&req.terminal_id)?;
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
        let terminal = shared.terminals.snapshot(&req.terminal_id)?;
        if let Ok(output) = shared.processes.transcript(terminal.process_id).await
            && let Some(SandboxFailure::ApplyFailed(detail)) =
                SandboxFailure::classify_exit(code, &output)
        {
            return Err(format!("acp: sandbox failed to apply: {detail}"));
        }
        Ok(WaitForTerminalExitResponse::new(AcpTerminalExit::status(
            code,
        )))
    }

    pub(super) async fn kill_terminal(
        &self,
        shared: &AcpShared,
        req: KillTerminalRequest,
    ) -> Result<KillTerminalResponse, String> {
        let terminal = shared.terminals.snapshot(&req.terminal_id)?;
        shared.processes.kill(terminal.process_id).await?;
        Ok(KillTerminalResponse::new())
    }

    pub(super) async fn release_terminal(
        &self,
        shared: &AcpShared,
        req: ReleaseTerminalRequest,
    ) -> Result<ReleaseTerminalResponse, String> {
        let terminal = shared.terminals.remove(&req.terminal_id)?;
        shared.processes.remove(terminal.process_id).await?;
        Ok(ReleaseTerminalResponse::new())
    }
}
