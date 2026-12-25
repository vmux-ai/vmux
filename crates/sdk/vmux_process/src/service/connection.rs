use std::collections::HashMap;

use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_ecs::TokioTask;
use vmux_transport::service::{ServiceProtocolConnection, ServiceProtocolHandle};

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

impl From<ProcessService> for ServiceProtocolHandle {
    fn from(service: ProcessService) -> Self {
        let processes = service.processes;
        Self::new(move |_local, outbound| {
            let (dispatch_tx, mut dispatch_rx) = mpsc::unbounded_channel::<(
                ClientMessage,
                oneshot::Sender<Result<(), ClientMessage>>,
            )>();
            let (disconnect_tx, mut disconnect_rx) =
                mpsc::unbounded_channel::<oneshot::Sender<()>>();
            let mut connection = ProcessConnection::new(processes.clone(), outbound);
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        reply = disconnect_rx.recv() => {
                            connection.disconnect().await;
                            if let Some(reply) = reply {
                                let _ = reply.send(());
                            }
                            break;
                        }
                        item = dispatch_rx.recv() => {
                            let Some((message, reply)) = item else {
                                connection.disconnect().await;
                                break;
                            };
                            let outcome = connection.dispatch(message).await;
                            let _ = reply.send(outcome);
                        }
                    }
                }
            });
            ServiceProtocolConnection::new(
                move |message| {
                    let tx = dispatch_tx.clone();
                    Box::pin(async move {
                        let (reply_tx, reply_rx) = oneshot::channel();
                        match tx.send((message, reply_tx)) {
                            Ok(()) => reply_rx.await.unwrap_or(Ok(())),
                            Err(send_err) => Err(send_err.0.0),
                        }
                    })
                },
                move || {
                    let tx = disconnect_tx.clone();
                    Box::pin(async move {
                        let (reply_tx, reply_rx) = oneshot::channel();
                        if tx.send(reply_tx).is_ok() {
                            let _ = reply_rx.await;
                        }
                    })
                },
            )
        })
    }
}

#[derive(Default)]
struct ProcessSubscriptions {
    attached: HashMap<ProcessId, TokioTask>,
    output_subs: HashMap<ProcessId, TokioTask>,
    directory_tasks: Vec<TokioTask>,
    created: Vec<ProcessId>,
}

impl ProcessSubscriptions {
    fn detach(&mut self, process_id: ProcessId) {
        self.attached.remove(&process_id);
        self.output_subs.remove(&process_id);
    }

    fn abort_tasks(&mut self) {
        self.attached.clear();
        self.output_subs.clear();
        self.directory_tasks.clear();
    }

    fn list_directories(
        &mut self,
        processes: &ProcessRuntime,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
        process_id: ProcessId,
        cwd: String,
        path: String,
    ) {
        if !self.attached.contains_key(&process_id) {
            return;
        }
        self.directory_tasks.retain(|task| !task.is_finished());
        let listing = DirectoryListing {
            processes: processes.clone(),
            outbound: outbound.clone(),
        };
        self.directory_tasks
            .push(TokioTask::from(listing.spawn(process_id, cwd, path)));
    }
    async fn create_process(
        &mut self,
        processes: &ProcessRuntime,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
        launch: ProcessLaunch,
        persistent: bool,
    ) {
        let process_id = launch.id;
        let response = match processes.create(launch).await {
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
        let _ = outbound.send(response);
    }

    async fn attach(
        &mut self,
        processes: &ProcessRuntime,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
        process_id: ProcessId,
    ) {
        let bridge = StreamBridge {
            processes: processes.clone(),
            outbound: outbound.clone(),
        };
        if let Some(task) = bridge.attach(process_id).await {
            self.detach(process_id);
            self.attached.insert(process_id, TokioTask::from(task));
        }
    }

    async fn subscribe_output(
        &mut self,
        processes: &ProcessRuntime,
        outbound: &mpsc::UnboundedSender<ServiceMessage>,
        process_id: ProcessId,
        enabled: bool,
    ) {
        self.output_subs.remove(&process_id);
        if enabled {
            let bridge = StreamBridge {
                processes: processes.clone(),
                outbound: outbound.clone(),
            };
            if let Some(task) = bridge.subscribe_output(process_id).await {
                self.output_subs.insert(process_id, TokioTask::from(task));
            }
        }
    }
}

struct ProcessConnection {
    processes: ProcessRuntime,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    subs: ProcessSubscriptions,
}

impl ProcessConnection {
    fn new(processes: ProcessRuntime, outbound: mpsc::UnboundedSender<ServiceMessage>) -> Self {
        Self {
            processes,
            outbound,
            subs: ProcessSubscriptions::default(),
        }
    }

    async fn dispatch(&mut self, message: ClientMessage) -> Result<(), ClientMessage> {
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
                let launch = ProcessLaunch {
                    id: process_id,
                    command,
                    args,
                    cwd,
                    env,
                    cols: cols.clamp(1, 1000),
                    rows: rows.clamp(1, 500),
                    keep_after_exit: false,
                    history_limit: history_limit.map(|v| v as usize),
                };
                self.subs
                    .create_process(&self.processes, &self.outbound, launch, persistent)
                    .await;
            }
            ClientMessage::AttachProcess { process_id } => {
                self.subs
                    .attach(&self.processes, &self.outbound, process_id)
                    .await;
            }
            ClientMessage::DetachProcess { process_id } => {
                self.subs.created.retain(|id| *id != process_id);
                self.subs.detach(process_id);
            }
            ClientMessage::KillProcess { process_id } => {
                self.subs.created.retain(|id| *id != process_id);
                let _ = self.processes.remove(process_id).await;
                self.subs.detach(process_id);
            }
            ClientMessage::SubscribeProcessOutput {
                process_id,
                enabled,
            } => {
                self.subs
                    .subscribe_output(&self.processes, &self.outbound, process_id, enabled)
                    .await;
            }
            ClientMessage::ChangeProcessDirectory {
                process_id,
                cwd,
                path,
            } => {
                if self.subs.attached.contains_key(&process_id)
                    && let Err(error) = self.processes.change_directory(process_id, cwd, path).await
                {
                    let _ = self.outbound.send(ServiceMessage::Error {
                        message: error.to_string(),
                    });
                }
            }
            ClientMessage::ListProcessDirectories {
                process_id,
                cwd,
                path,
            } => self
                .subs
                .list_directories(&self.processes, &self.outbound, process_id, cwd, path),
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
    }

    async fn disconnect(&mut self) {
        self.subs.abort_tasks();
        for process_id in self.subs.created.drain(..) {
            let _ = self.processes.remove(process_id).await;
        }
    }
}
