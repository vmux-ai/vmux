use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};
use vmux_ecs::AsyncTaskHandle;
use vmux_transport::service::{ServiceProtocolConnection, ServiceProtocolHandle};

use super::dispatch::{DirectoryListing, InputDispatch};
use super::streams::StreamBridge;
use crate::{Launch, RemoveProcess, Runtime, RuntimeCall};

pub struct Service {
    processes: Runtime,
}

impl From<Runtime> for Service {
    fn from(processes: Runtime) -> Self {
        Self { processes }
    }
}

impl From<Service> for ServiceProtocolHandle {
    fn from(service: Service) -> Self {
        let processes = service.processes;
        Self(Arc::new(move |_local, outbound| {
            let (dispatch_tx, mut dispatch_rx) = mpsc::unbounded_channel::<(
                ClientMessage,
                oneshot::Sender<Result<(), ClientMessage>>,
            )>();
            let (disconnect_tx, mut disconnect_rx) =
                mpsc::unbounded_channel::<oneshot::Sender<()>>();
            let mut connection = ProcessConnection {
                processes: processes.clone(),
                outbound,
                attached: HashMap::new(),
                output_subs: HashMap::new(),
                directory_tasks: Vec::new(),
                created: Vec::new(),
            };
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        biased;
                        reply = disconnect_rx.recv() => {
                            connection.attached.clear();
                            connection.output_subs.clear();
                            connection.directory_tasks.clear();
                            for process_id in connection.created.drain(..) {
                                let _ = RuntimeCall::from((&connection.processes, RemoveProcess(process_id))).await;
                            }
                            if let Some(reply) = reply {
                                let _ = reply.send(());
                            }
                            break;
                        }
                        item = dispatch_rx.recv() => {
                            let Some((message, reply)) = item else {
                                connection.attached.clear();
                                connection.output_subs.clear();
                                connection.directory_tasks.clear();
                                for process_id in connection.created.drain(..) {
                                    let _ = RuntimeCall::from((&connection.processes, RemoveProcess(process_id))).await;
                                }
                                break;
                            };
                            let outcome = ProcessSubscriptions::from((&mut connection, message)).await;
                            let _ = reply.send(outcome);
                        }
                    }
                }
            });
            ServiceProtocolConnection::from((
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
            ))
        }))
    }
}

struct ProcessConnection {
    processes: Runtime,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
    attached: HashMap<ProcessId, AsyncTaskHandle>,
    output_subs: HashMap<ProcessId, AsyncTaskHandle>,
    directory_tasks: Vec<AsyncTaskHandle>,
    created: Vec<ProcessId>,
}

struct ProcessSubscriptions<'a>(
    Pin<Box<dyn Future<Output = Result<(), ClientMessage>> + Send + 'a>>,
);

impl Future for ProcessSubscriptions<'_> {
    type Output = Result<(), ClientMessage>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().0.as_mut().poll(cx)
    }
}

impl<'a> From<(&'a mut ProcessConnection, Launch, bool)> for ProcessSubscriptions<'a> {
    fn from((connection, launch, persistent): (&'a mut ProcessConnection, Launch, bool)) -> Self {
        Self(Box::pin(async move {
            let process_id = launch.id;
            let response = match RuntimeCall::from((&connection.processes, launch)).await {
                Ok(created) => {
                    if !persistent {
                        connection.created.push(created.id);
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
            let _ = connection.outbound.send(response);
            Ok(())
        }))
    }
}

impl<'a> From<(&'a mut ProcessConnection, ProcessId, Option<bool>)> for ProcessSubscriptions<'a> {
    fn from(
        (connection, process_id, output_toggle): (
            &'a mut ProcessConnection,
            ProcessId,
            Option<bool>,
        ),
    ) -> Self {
        Self(Box::pin(async move {
            match output_toggle {
                None => {
                    if let Some(task) = StreamBridge::from((
                        connection.processes.clone(),
                        connection.outbound.clone(),
                        process_id,
                    ))
                    .await
                    {
                        connection.attached.remove(&process_id);
                        connection.output_subs.remove(&process_id);
                        connection
                            .attached
                            .insert(process_id, AsyncTaskHandle::from(task));
                    }
                }
                Some(enabled) => {
                    connection.output_subs.remove(&process_id);
                    if enabled
                        && let Some(task) = StreamBridge::from((
                            connection.processes.clone(),
                            connection.outbound.clone(),
                            process_id,
                            (),
                        ))
                        .await
                    {
                        connection
                            .output_subs
                            .insert(process_id, AsyncTaskHandle::from(task));
                    }
                }
            }
            Ok(())
        }))
    }
}

impl<'a> From<(&'a mut ProcessConnection, ClientMessage)> for ProcessSubscriptions<'a> {
    fn from((connection, message): (&'a mut ProcessConnection, ClientMessage)) -> Self {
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
                let launch = Launch {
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
                Self::from((connection, launch, persistent))
            }
            ClientMessage::AttachProcess { process_id } => {
                Self::from((connection, process_id, None))
            }
            ClientMessage::SubscribeProcessOutput {
                process_id,
                enabled,
            } => Self::from((connection, process_id, Some(enabled))),
            other => Self(Box::pin(async move {
                match other {
                    ClientMessage::DetachProcess { process_id } => {
                        connection.created.retain(|id| *id != process_id);
                        connection.attached.remove(&process_id);
                        connection.output_subs.remove(&process_id);
                    }
                    ClientMessage::KillProcess { process_id } => {
                        connection.created.retain(|id| *id != process_id);
                        let _ =
                            RuntimeCall::from((&connection.processes, RemoveProcess(process_id)))
                                .await;
                        connection.attached.remove(&process_id);
                        connection.output_subs.remove(&process_id);
                    }
                    ClientMessage::ChangeProcessDirectory {
                        process_id,
                        cwd,
                        path,
                    } => {
                        if connection.attached.contains_key(&process_id)
                            && let Err(error) =
                                RuntimeCall::from((&connection.processes, process_id, cwd, path))
                                    .await
                        {
                            let _ = connection.outbound.send(ServiceMessage::Error {
                                message: error.to_string(),
                            });
                        }
                    }
                    ClientMessage::ListProcessDirectories {
                        process_id,
                        cwd,
                        path,
                    } => {
                        if connection.attached.contains_key(&process_id) {
                            connection
                                .directory_tasks
                                .retain(|task| !task.0.as_ref().is_none_or(|h| h.is_finished()));
                            let listing = DirectoryListing::from((
                                connection.processes.clone(),
                                connection.outbound.clone(),
                                process_id,
                                cwd,
                                path,
                            ));
                            connection
                                .directory_tasks
                                .push(AsyncTaskHandle::from(listing.0));
                        }
                    }
                    other => {
                        InputDispatch::from((
                            connection.processes.clone(),
                            connection.outbound.clone(),
                            other,
                        ))
                        .await?;
                    }
                }
                Ok(())
            })),
        }
    }
}
