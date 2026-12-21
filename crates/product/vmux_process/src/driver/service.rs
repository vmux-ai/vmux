use std::collections::HashMap;
use std::path::Path;

use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{ClientMessage, CommandLifecycleKind, ProcessId, ServiceMessage};
use vmux_transport::service::{RemoteFuture, ServiceProtocolConnection, ServiceProtocolDriver};

use crate::viewport::{ProcessCommandLifecycle, ProcessUpdate};
use crate::{ProcessLaunch, ProcessRuntime};

pub struct ProcessService {
    processes: ProcessRuntime,
}

impl ProcessService {
    pub fn new(processes: ProcessRuntime) -> Self {
        Self { processes }
    }
}

impl ServiceProtocolDriver for ProcessService {
    fn connect(
        &self,
        outbound: mpsc::UnboundedSender<ServiceMessage>,
    ) -> Box<dyn ServiceProtocolConnection> {
        Box::new(ProcessConnection {
            processes: self.processes.clone(),
            outbound,
            attached: HashMap::new(),
            output_subs: HashMap::new(),
            directory_tasks: Vec::new(),
            created: Vec::new(),
        })
    }
}

struct ProcessConnection {
    processes: ProcessRuntime,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    attached: HashMap<ProcessId, tokio::task::JoinHandle<()>>,
    output_subs: HashMap<ProcessId, tokio::task::JoinHandle<()>>,
    directory_tasks: Vec<tokio::task::JoinHandle<()>>,
    created: Vec<ProcessId>,
}

struct ProcessConnectionMut<'a>(&'a mut ProcessConnection);

impl ProcessConnection {
    async fn read_directories(
        processes: &ProcessRuntime,
        process_id: ProcessId,
        cwd: &str,
        path: &str,
    ) -> Result<Vec<String>, String> {
        let current = processes.list().await?;
        if !current
            .iter()
            .any(|process| process.id == process_id && process.cwd == cwd)
        {
            return Err("terminal directory has changed".to_string());
        }
        let root = Path::new(path);
        if !root.is_absolute() {
            return Err("terminal directory is not absolute".into());
        }
        let mut directories = Vec::new();
        if let Some(parent) = root.parent() {
            directories.push(parent.to_string_lossy().into_owned());
        }
        let mut entries = tokio::fs::read_dir(root)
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

impl ProcessConnectionMut<'_> {
    async fn dispatch(self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
            ClientMessage::CreateProcess {
                process_id,
                command,
                args,
                cwd,
                env,
                cols,
                rows,
                persistent,
                history_limit,
            } => {
                ProcessConnectionMut(self.0)
                    .create_process(
                        ProcessLaunch {
                            id: process_id,
                            command,
                            args,
                            cwd,
                            env,
                            cols: cols.clamp(1, 1000),
                            rows: rows.clamp(1, 500),
                            keep_after_exit: false,
                            history_limit: history_limit.map(|v| v as usize),
                        },
                        persistent,
                    )
                    .await;
            }
            ClientMessage::AttachProcess { process_id } => {
                ProcessConnectionMut(self.0)
                    .attach_process(process_id)
                    .await;
            }
            ClientMessage::DetachProcess { process_id } => {
                self.0.created.retain(|id| *id != process_id);
                ProcessConnectionMut(self.0).detach(process_id);
            }
            ClientMessage::ProcessInput { process_id, data } => {
                let _ = self.0.processes.input(process_id, data).await;
            }
            ClientMessage::ChangeProcessDirectory {
                process_id,
                cwd,
                path,
            } => {
                ProcessConnectionMut(self.0)
                    .change_directory(process_id, cwd, path)
                    .await;
            }
            ClientMessage::ListProcessDirectories {
                process_id,
                cwd,
                path,
            } => ProcessConnectionMut(self.0).list_directories(process_id, cwd, path),
            ClientMessage::MouseWheel {
                process_id,
                up,
                col,
                row,
                modifiers,
            } => {
                let _ = self
                    .0
                    .processes
                    .mouse_wheel(process_id, up, col, row, modifiers)
                    .await;
            }
            ClientMessage::ScrollWindow {
                process_id,
                top_row,
                follow,
            } => {
                let _ = self
                    .0
                    .processes
                    .scroll_window(process_id, top_row, follow)
                    .await;
            }
            ClientMessage::ResizeProcess {
                process_id,
                cols,
                rows,
            } => {
                let _ = self
                    .0
                    .processes
                    .resize(process_id, cols.clamp(1, 1000), rows.clamp(1, 500))
                    .await;
            }
            other => {
                return ProcessConnectionMut(self.0)
                    .dispatch_selection_or_copy(other)
                    .await;
            }
        }
        Ok(())
    }

    async fn dispatch_selection_or_copy(self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
            ClientMessage::ListProcesses => {
                let _ = self.0.outbound.send(ServiceMessage::ProcessList {
                    processes: self.0.processes.list().await.unwrap_or_default(),
                });
            }
            ClientMessage::KillProcess { process_id } => {
                self.0.created.retain(|id| *id != process_id);
                let _ = self.0.processes.remove(process_id).await;
                ProcessConnectionMut(self.0).detach(process_id);
            }
            ClientMessage::RequestSnapshot { process_id } => {
                let response = match self.0.processes.snapshot(process_id).await {
                    Ok(snapshot) => ServiceMessage::Snapshot {
                        process_id,
                        lines: snapshot.lines,
                        cursor: snapshot.cursor,
                        cols: snapshot.cols,
                        rows: snapshot.rows,
                    },
                    Err(_) => ServiceMessage::Error {
                        message: format!("process not found: {process_id}"),
                    },
                };
                let _ = self.0.outbound.send(response);
            }
            ClientMessage::SetSelection { process_id, range } => {
                let _ = self.0.processes.set_selection(process_id, range).await;
            }
            ClientMessage::ExtendSelectionTo {
                process_id,
                col,
                row,
            } => {
                let _ = self
                    .0
                    .processes
                    .extend_selection(process_id, col, row)
                    .await;
            }
            ClientMessage::SelectWordAt {
                process_id,
                col,
                row,
            } => {
                let _ = self.0.processes.select_word(process_id, col, row).await;
            }
            ClientMessage::SelectLineAt { process_id, row } => {
                let _ = self.0.processes.select_line(process_id, row).await;
            }
            ClientMessage::SubscribeProcessOutput {
                process_id,
                enabled,
            } => {
                ProcessConnectionMut(self.0)
                    .subscribe_process_output(process_id, enabled)
                    .await;
            }
            ClientMessage::GetSelectionText { process_id } => {
                let _ = self.0.outbound.send(ServiceMessage::SelectionText {
                    process_id,
                    text: self
                        .0
                        .processes
                        .selection_text(process_id)
                        .await
                        .unwrap_or_default(),
                });
            }
            ClientMessage::EnterCopyMode { process_id } => {
                let _ = self.0.processes.enter_copy_mode(process_id).await;
            }
            ClientMessage::ExitCopyMode { process_id } => {
                let _ = self.0.processes.exit_copy_mode(process_id).await;
            }
            ClientMessage::CopyModeKey { process_id, key } => {
                if let Ok(Some(text)) = self.0.processes.copy_mode_key(process_id, key).await {
                    let _ = self
                        .0
                        .outbound
                        .send(ServiceMessage::SelectionText { process_id, text });
                }
            }
            other => return Err(other),
        }
        Ok(())
    }

    async fn create_process(self, launch: ProcessLaunch, persistent: bool) {
        let process_id = launch.id;
        let response = match self.0.processes.create(launch).await {
            Ok(created) => {
                if !persistent {
                    self.0.created.push(created.id);
                }
                ServiceMessage::ProcessCreated {
                    process_id: created.id,
                    pid: created.pid,
                }
            }
            Err(reason) => ServiceMessage::ProcessCreateFailed { process_id, reason },
        };
        let _ = self.0.outbound.send(response);
    }

    async fn attach_process(self, process_id: ProcessId) {
        let Ok(mut updates) = self.0.processes.subscribe(process_id).await else {
            let _ = self.0.outbound.send(ServiceMessage::Error {
                message: format!("process not found: {process_id}"),
            });
            return;
        };
        ProcessConnectionMut(&mut *self.0).detach(process_id);
        let outbound = self.0.outbound.clone();
        let task = tokio::spawn(async move {
            loop {
                match updates.recv().await {
                    Ok(update) => {
                        let message = match update {
                            ProcessUpdate::Viewport(patch) => ServiceMessage::ViewportPatch {
                                process_id,
                                changed_lines: patch.changed_lines,
                                cursor: patch.cursor,
                                cols: patch.cols,
                                rows: patch.rows,
                                selection: patch.selection,
                                copy_mode: patch.copy_mode,
                                full: patch.full,
                                first_row: patch.first_row,
                                total_rows: patch.total_rows,
                                alt: patch.alt,
                                mouse: patch.mouse,
                                evicted_total: patch.evicted_total,
                            },
                            ProcessUpdate::Exited { exit_code } => ServiceMessage::ProcessExited {
                                process_id,
                                exit_code,
                            },
                            ProcessUpdate::Title(title) => {
                                ServiceMessage::ProcessTitle { process_id, title }
                            }
                            ProcessUpdate::Directory { cwd, ready } => {
                                ServiceMessage::ProcessDirectory {
                                    process_id,
                                    cwd,
                                    ready,
                                }
                            }
                            ProcessUpdate::Bell => ServiceMessage::Bell { process_id },
                            ProcessUpdate::ClipboardWrite(text) => {
                                ServiceMessage::ClipboardWrite { process_id, text }
                            }
                            ProcessUpdate::CommandLifecycle(lifecycle) => {
                                ServiceMessage::CommandLifecycle {
                                    process_id,
                                    kind: match lifecycle {
                                        ProcessCommandLifecycle::Started => {
                                            CommandLifecycleKind::Started
                                        }
                                        ProcessCommandLifecycle::Ended { exit_code } => {
                                            CommandLifecycleKind::Ended { exit_code }
                                        }
                                    },
                                }
                            }
                            ProcessUpdate::Mode(mode) => ServiceMessage::TerminalMode {
                                process_id,
                                mouse_capture: mode.mouse_capture,
                                copy_mode: mode.copy_mode,
                                alt_screen: mode.alt_screen,
                                focus_reporting: mode.focus_reporting,
                            },
                        };
                        if outbound.send(message).is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "service stream lagged; frames were dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        self.0.attached.insert(process_id, task);
    }

    async fn subscribe_process_output(self, process_id: ProcessId, enabled: bool) {
        if let Some(task) = self.0.output_subs.remove(&process_id) {
            task.abort();
        }
        if !enabled {
            return;
        }
        let Ok(mut rx) = self.0.processes.subscribe_output(process_id).await else {
            let _ = self.0.outbound.send(ServiceMessage::Error {
                message: format!("process not found: {process_id}"),
            });
            return;
        };
        let outbound = self.0.outbound.clone();
        let task = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(data) => {
                        if outbound
                            .send(ServiceMessage::ProcessOutput { process_id, data })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "process output stream lagged; chunks dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        self.0.output_subs.insert(process_id, task);
    }

    async fn change_directory(self, process_id: ProcessId, cwd: String, path: String) {
        if !self.0.attached.contains_key(&process_id) {
            return;
        }
        if let Err(message) = self
            .0
            .processes
            .change_directory(process_id, cwd, path)
            .await
        {
            let _ = self.0.outbound.send(ServiceMessage::Error { message });
        }
    }

    fn list_directories(self, process_id: ProcessId, cwd: String, path: String) {
        if !self.0.attached.contains_key(&process_id) {
            return;
        }
        self.0.directory_tasks.retain(|task| !task.is_finished());
        let processes = self.0.processes.clone();
        let outbound = self.0.outbound.clone();
        let task = tokio::spawn(async move {
            let result =
                ProcessConnection::read_directories(&processes, process_id, &cwd, &path).await;
            let (directories, error) = match result {
                Ok(directories) => (directories, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            let _ = outbound.send(ServiceMessage::ProcessDirectories {
                process_id,
                cwd,
                path,
                directories,
                error,
            });
        });
        self.0.directory_tasks.push(task);
    }

    fn detach(self, process_id: ProcessId) {
        if let Some(task) = self.0.attached.remove(&process_id) {
            task.abort();
        }
        if let Some(task) = self.0.output_subs.remove(&process_id) {
            task.abort();
        }
    }

    fn abort_tasks(self) {
        for (_, task) in self.0.attached.drain() {
            task.abort();
        }
        for (_, task) in self.0.output_subs.drain() {
            task.abort();
        }
        for task in self.0.directory_tasks.drain(..) {
            task.abort();
        }
    }

    async fn disconnect(self) {
        ProcessConnectionMut(&mut *self.0).abort_tasks();
        for process_id in self.0.created.drain(..) {
            let _ = self.0.processes.remove(process_id).await;
        }
    }
}

impl ServiceProtocolConnection for ProcessConnection {
    fn dispatch(&mut self, message: ClientMessage) -> RemoteFuture<'_, Result<(), ClientMessage>> {
        Box::pin(ProcessConnectionMut(self).dispatch(message))
    }

    fn disconnect(&mut self) -> RemoteFuture<'_, ()> {
        Box::pin(ProcessConnectionMut(self).disconnect())
    }
}

impl Drop for ProcessConnection {
    fn drop(&mut self) {
        ProcessConnectionMut(self).abort_tasks();
    }
}
