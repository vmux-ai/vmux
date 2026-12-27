use bevy_ecs::prelude::Bundle;
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_app::prelude::App;
use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;
use vmux_acp::AcpServicePlugin;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_api::session::ClientOpId;
use vmux_contract::service::{Operations, Protocols, Remote};
use vmux_ecs::TokioRuntime;
use vmux_ecs::channel::ChannelSender;
use vmux_process::{ProcessPlugin, ProcessRuntime, ProcessRuntimeHandle, ProcessService};
use vmux_transport::service::{
    RemoteOperationHandle, ServiceProtocolConnection, ServiceProtocolHandle,
};
use vmux_transport::{Executor, Wake};

use super::bridge::ServiceDriver;

type ProtocolList = Vec<ServiceProtocolHandle>;

struct EmbeddedOperations {
    claim: tokio_mpsc::UnboundedSender<(ClientOpId, tokio::sync::oneshot::Sender<bool>)>,
    release: tokio_mpsc::UnboundedSender<ClientOpId>,
}

impl EmbeddedOperations {
    fn spawn(handle: &tokio::runtime::Handle) -> Self {
        let (claim, mut claim_rx) =
            tokio_mpsc::unbounded_channel::<(ClientOpId, tokio::sync::oneshot::Sender<bool>)>();
        let (release, mut release_rx) = tokio_mpsc::unbounded_channel::<ClientOpId>();
        handle.spawn(async move {
            let mut seen = HashSet::new();
            loop {
                tokio::select! {
                    item = claim_rx.recv() => {
                        let Some((id, reply)) = item else { break };
                        let _ = reply.send(seen.insert(id));
                    }
                    item = release_rx.recv() => {
                        let Some(id) = item else { break };
                        seen.remove(&id);
                    }
                }
            }
        });
        Self { claim, release }
    }
}

impl From<EmbeddedOperations> for RemoteOperationHandle {
    fn from(operations: EmbeddedOperations) -> Self {
        let claim_tx = operations.claim;
        let release_tx = operations.release;
        Self::new(
            move |id| {
                let tx = claim_tx.clone();
                Box::pin(async move {
                    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
                    if tx.send((id, reply_tx)).is_err() {
                        return false;
                    }
                    reply_rx.await.unwrap_or(false)
                })
            },
            move |id| {
                let _ = release_tx.send(id);
                Box::pin(async {})
            },
        )
    }
}

pub(super) struct EmbeddedService(pub(super) TokioRuntime);

impl EmbeddedService {
    pub(super) fn start(self) -> Result<ServiceDriver, String> {
        let runtime = self.0;
        let (wake_tx, wake_rx) = tokio_mpsc::unbounded_channel::<()>();
        let (process_runtime, bundle) = ProcessRuntime::new(wake_tx.clone());
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<ClientMessage>();
        let (raw_tx, mut raw_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let (msg_tx, msg_rx) = ChannelSender::<Option<ServiceMessage>>::unbounded();
        let stop = Arc::new(AtomicBool::new(false));
        let (worker, registered_protocols) = EmbeddedWorker(runtime.clone()).spawn(
            Arc::clone(&stop),
            wake_tx,
            wake_rx,
            process_runtime.clone(),
            bundle,
        )?;
        let forward_msg_tx = msg_tx.clone();
        runtime.handle.spawn(async move {
            while let Some(message) = raw_rx.recv().await {
                if forward_msg_tx.send(Some(message)).is_err() {
                    break;
                }
            }
            let _ = forward_msg_tx.send(None);
        });
        let driver = Self::spawn_bridge(
            runtime.clone(),
            Arc::clone(&stop),
            process_runtime,
            registered_protocols,
            cmd_rx,
            raw_tx,
        );
        Ok(ServiceDriver {
            is_daemon: false,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_tx,
            msg_rx,
            stop,
            disconnected: Arc::new(AtomicBool::new(false)),
            reader: Mutex::new(None),
            driver: Mutex::new(Some(driver)),
            worker: Mutex::new(Some(worker)),
            runtime,
        })
    }

    fn spawn_bridge(
        runtime: TokioRuntime,
        stop: Arc<AtomicBool>,
        process_runtime: ProcessRuntime,
        registered_protocols: ProtocolList,
        mut cmd_rx: tokio_mpsc::UnboundedReceiver<ClientMessage>,
        raw_tx: tokio_mpsc::UnboundedSender<ServiceMessage>,
    ) -> JoinHandle<()> {
        runtime.handle.spawn(async move {
            let process_service =
                ServiceProtocolHandle::from(ProcessService::new(process_runtime.clone()));
            let mut connections: Vec<ServiceProtocolConnection> = registered_protocols
                .iter()
                .map(|driver| driver.connect(raw_tx.clone()))
                .collect();
            connections.push(process_service.connect(raw_tx));
            while let Some(command) = cmd_rx.recv().await {
                let mut pending = Some(command);
                for connection in &mut connections {
                    let Some(message) = pending.take() else {
                        break;
                    };
                    if let Err(unhandled) = connection.dispatch(message).await {
                        pending = Some(unhandled);
                    }
                }
            }
            for connection in &mut connections {
                connection.disconnect().await;
            }
            let _ = process_runtime.shutdown().await;
            stop.store(true, Ordering::Release);
        })
    }
}

struct EmbeddedWorker(TokioRuntime);

impl EmbeddedWorker {
    fn spawn(
        self,
        stop: Arc<AtomicBool>,
        wake_tx: tokio_mpsc::UnboundedSender<()>,
        mut wake_rx: tokio_mpsc::UnboundedReceiver<()>,
        process_runtime: ProcessRuntime,
        bundle: impl Bundle,
    ) -> Result<(JoinHandle<()>, ProtocolList), String> {
        let runtime = self.0;
        let (proto_tx, proto_rx) = tokio::sync::oneshot::channel::<ProtocolList>();
        let handle = runtime.handle.clone();
        let worker = runtime.handle.spawn_blocking(move || {
            let mut app = App::new();
            app.add_plugins((
                vmux_ecs::ErrorHandlerPlugin::default(),
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                ProcessPlugin,
                AcpServicePlugin,
            ));
            let server = app
                .world_mut()
                .spawn((
                    Executor(handle.clone()),
                    Wake(wake_tx),
                    ProcessRuntimeHandle(process_runtime),
                    Operations(RemoteOperationHandle::from(EmbeddedOperations::spawn(
                        &handle,
                    ))),
                    Protocols::default(),
                    Remote::default(),
                    bundle,
                ))
                .id();
            app.finish();
            app.cleanup();
            app.update();
            let protocols = app
                .world()
                .get::<Protocols>(server)
                .map(|registered| registered.0.clone())
                .unwrap_or_default();
            let _ = proto_tx.send(protocols);
            while !stop.load(Ordering::Acquire) {
                app.update();
                match handle.block_on(async {
                    tokio::time::timeout(Duration::from_millis(16), wake_rx.recv()).await
                }) {
                    Ok(Some(())) => while wake_rx.try_recv().is_ok() {},
                    Ok(None) => break,
                    Err(_) => {}
                }
            }
        });
        let protocols = runtime.handle.block_on(proto_rx).unwrap_or_default();
        Ok((worker, protocols))
    }
}
