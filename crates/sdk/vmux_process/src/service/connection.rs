use std::collections::HashMap;

use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_ecs::TokioTask;
use vmux_transport::service::{RemoteFuture, ServiceProtocolConnection, ServiceProtocolDriver};

use super::dispatch::{DirectoryListing, InputDispatch};
use super::streams::StreamBridge;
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
    attached: HashMap<ProcessId, TokioTask>,
    output_subs: HashMap<ProcessId, TokioTask>,
    directory_tasks: Vec<TokioTask>,
    created: Vec<ProcessId>,
}

impl ProcessConnection {
    async fn create_process(&mut self, launch: ProcessLaunch, persistent: bool) {
        let process_id = launch.id;
        let response = match self.processes.create(launch).await {
            Ok(created) => {
                if !persistent {
                    self.created.push(created.id);
                }
                ServiceMessage::ProcessCreated {
                    process_id: created.id,
                    pid: created.pid,
                }
            }
            Err(reason) => ServiceMessage::ProcessCreateFailed {
                process_id,
                reason: reason.to_string(),
            },
        };
        let _ = self.outbound.send(response);
    }

    async fn change_directory(&mut self, process_id: ProcessId, cwd: String, path: String) {
        if !self.attached.contains_key(&process_id) {
            return;
        }
        if let Err(error) = self.processes.change_directory(process_id, cwd, path).await {
            let _ = self.outbound.send(ServiceMessage::Error {
                message: error.to_string(),
            });
        }
    }

    fn list_directories(&mut self, process_id: ProcessId, cwd: String, path: String) {
        if !self.attached.contains_key(&process_id) {
            return;
        }
        self.directory_tasks.retain(|task| !task.is_finished());
        let listing = DirectoryListing {
            processes: self.processes.clone(),
            outbound: self.outbound.clone(),
        };
        self.directory_tasks
            .push(TokioTask::from(listing.spawn(process_id, cwd, path)));
    }

    fn detach(&mut self, process_id: ProcessId) {
        self.attached.remove(&process_id);
        self.output_subs.remove(&process_id);
    }

    fn abort_tasks(&mut self) {
        self.attached.clear();
        self.output_subs.clear();
        self.directory_tasks.clear();
    }
}

impl ServiceProtocolConnection for ProcessConnection {
    fn dispatch(&mut self, message: ClientMessage) -> RemoteFuture<'_, Result<(), ClientMessage>> {
        Box::pin(async move {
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
                    self.create_process(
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
                    let bridge = StreamBridge {
                        processes: self.processes.clone(),
                        outbound: self.outbound.clone(),
                    };
                    if let Some(task) = bridge.attach(process_id).await {
                        self.detach(process_id);
                        self.attached.insert(process_id, TokioTask::from(task));
                    }
                }
                ClientMessage::DetachProcess { process_id } => {
                    self.created.retain(|id| *id != process_id);
                    self.detach(process_id);
                }
                ClientMessage::KillProcess { process_id } => {
                    self.created.retain(|id| *id != process_id);
                    let _ = self.processes.remove(process_id).await;
                    self.detach(process_id);
                }
                ClientMessage::SubscribeProcessOutput {
                    process_id,
                    enabled,
                } => {
                    self.output_subs.remove(&process_id);
                    if enabled {
                        let bridge = StreamBridge {
                            processes: self.processes.clone(),
                            outbound: self.outbound.clone(),
                        };
                        if let Some(task) = bridge.subscribe_output(process_id).await {
                            self.output_subs.insert(process_id, TokioTask::from(task));
                        }
                    }
                }
                ClientMessage::ChangeProcessDirectory {
                    process_id,
                    cwd,
                    path,
                } => self.change_directory(process_id, cwd, path).await,
                ClientMessage::ListProcessDirectories {
                    process_id,
                    cwd,
                    path,
                } => self.list_directories(process_id, cwd, path),
                other => {
                    InputDispatch {
                        processes: self.processes.clone(),
                        outbound: self.outbound.clone(),
                    }
                    .dispatch(other)
                    .await?;
                }
            }
            Ok(())
        })
    }

    fn disconnect(&mut self) -> RemoteFuture<'_, ()> {
        Box::pin(async move {
            self.abort_tasks();
            for process_id in self.created.drain(..) {
                let _ = self.processes.remove(process_id).await;
            }
        })
    }
}
