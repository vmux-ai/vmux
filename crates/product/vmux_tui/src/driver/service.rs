use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy::prelude::App;
use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;
use vmux_acp::AcpServicePlugin;
use vmux_api::protocol::{
    AgentCommandResult, AgentRequest, AgentRequestId, AgentTuiWindowOpen, ClientMessage, ProcessId,
    ServiceMessage,
};
use vmux_api::session::ClientOpId;
use vmux_ecs::TokioRuntime;
use vmux_ecs::service::{Executor, Operations, Protocols, Remote, Wake};
use vmux_process::{ProcessPlugin, ProcessRuntime, ProcessRuntimeHandle, ProcessService};
use vmux_transport::service::{
    RemoteFuture, RemoteOperationStore, ServiceConnection, ServiceProtocolConnection,
    ServiceProtocolDriver,
};

use crate::theme::ThemePreset;

type ProtocolList = Vec<Arc<dyn ServiceProtocolDriver>>;

#[derive(Default)]
struct EmbeddedOperations(Mutex<HashSet<ClientOpId>>);

impl RemoteOperationStore for EmbeddedOperations {
    fn claim(&self, id: ClientOpId) -> RemoteFuture<'_, bool> {
        let claimed = self
            .0
            .lock()
            .map(|mut seen| seen.insert(id))
            .unwrap_or(false);
        Box::pin(async move { claimed })
    }

    fn release(&self, id: ClientOpId) -> RemoteFuture<'_, ()> {
        if let Ok(mut seen) = self.0.lock() {
            seen.remove(&id);
        }
        Box::pin(async {})
    }
}

pub(crate) struct ServiceDriver {
    is_daemon: bool,
    cmd_tx: Mutex<Option<tokio_mpsc::UnboundedSender<ClientMessage>>>,
    msg_rx: Mutex<tokio_mpsc::UnboundedReceiver<ServiceMessage>>,
    waker: Arc<Mutex<Option<Waker>>>,
    stop: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
    reader: Mutex<Option<JoinHandle<()>>>,
    driver: Mutex<Option<JoinHandle<()>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
    _runtime: TokioRuntime,
}

impl Drop for ServiceDriver {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            tx.take();
        }
        if let Ok(mut handle) = self.driver.lock()
            && let Some(driver) = handle.take()
        {
            if tokio::runtime::Handle::try_current().is_ok() {
                driver.abort();
            } else if self.is_daemon {
                let _ = vmux_ecs::TokioRuntimeOps(&self._runtime)
                    .handle()
                    .block_on(async {
                        let _ = tokio::time::timeout(Duration::from_millis(500), driver).await;
                    });
            } else {
                let _ = vmux_ecs::TokioRuntimeOps(&self._runtime)
                    .handle()
                    .block_on(driver);
            }
        }
        if let Ok(mut handle) = self.reader.lock()
            && let Some(reader) = handle.take()
        {
            reader.abort();
        }
        self.stop.store(true, Ordering::Release);
        if let Ok(mut handle) = self.worker.lock()
            && let Some(worker) = handle.take()
        {
            if tokio::runtime::Handle::try_current().is_ok() {
                worker.abort();
            } else {
                let _ = vmux_ecs::TokioRuntimeOps(&self._runtime)
                    .handle()
                    .block_on(worker);
            }
        }
    }
}

impl ServiceDriver {
    pub(crate) fn request_open_tui_window(
        cwd: &Path,
        theme: Option<ThemePreset>,
    ) -> Result<(), String> {
        if !vmux_profile::ServicePaths::current().socket().exists() {
            return Err("Desktop service unavailable".into());
        }
        let anchor = std::env::var("VMUX_PROCESS_ID")
            .ok()
            .and_then(|v| v.parse::<ProcessId>().ok());
        let runtime = TokioRuntime::new();
        let payload = AgentTuiWindowOpen {
            cwd: Some(cwd.to_string_lossy().into_owned()),
            theme: theme.map(|preset| preset.id().to_owned()),
        };
        let request_id = AgentRequestId::new();
        vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .block_on(async move {
                let conn =
                    tokio::time::timeout(Duration::from_millis(500), ServiceConnection::connect())
                        .await
                        .map_err(|_| "Timed out connecting to Desktop service".to_owned())?
                        .map_err(|error| error.to_string())?;
                conn.send(&ClientMessage::AgentRequest {
                    request_id,
                    anchor,
                    request: AgentRequest::encode(&payload)?,
                })
                .await
                .map_err(|error| error.to_string())?;
                let reply = tokio::time::timeout(Duration::from_millis(1500), async {
                    while let Ok(Some(message)) = conn.recv().await {
                        if let ServiceMessage::AgentCommandResult {
                            request_id: id,
                            result,
                        } = message
                            && id == request_id
                        {
                            return Ok(result);
                        }
                    }
                    Err("Desktop service closed before reply".to_owned())
                })
                .await
                .map_err(|_| "Timed out waiting for Desktop TUI window".to_owned())??;
                match reply {
                    AgentCommandResult::Ok | AgentCommandResult::Text(_) => Ok(()),
                    AgentCommandResult::Error(message) => Err(message),
                }
            })
    }

    pub(crate) fn connect(prefer_daemon: bool) -> Result<Self, String> {
        let runtime = TokioRuntime::new();
        if prefer_daemon && let Some(driver) = Self::connect_daemon(runtime.clone()) {
            return Ok(driver);
        }
        Self::start_embedded(runtime)
    }

    pub(crate) fn is_daemon(&self) -> bool {
        self.is_daemon
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        if let Ok(mut slot) = self.waker.lock() {
            *slot = Some(waker);
        }
    }

    pub(crate) fn send(&self, message: ClientMessage) {
        if let Ok(tx) = self.cmd_tx.lock()
            && tx
                .as_ref()
                .is_none_or(|sender| sender.send(message).is_err())
        {
            self.disconnected.store(true, Ordering::Release);
            Self::notify(&self.waker);
        }
    }

    pub(crate) fn drain(&self) -> (Vec<ServiceMessage>, bool) {
        let mut messages = Vec::new();
        let mut disconnected = self.disconnected.load(Ordering::Acquire);
        if let Ok(mut rx) = self.msg_rx.lock() {
            loop {
                match rx.try_recv() {
                    Ok(message) => messages.push(message),
                    Err(tokio_mpsc::error::TryRecvError::Empty) => break,
                    Err(tokio_mpsc::error::TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }
        if disconnected {
            self.disconnected.store(true, Ordering::Release);
        }
        (messages, disconnected)
    }

    fn notify(waker: &Arc<Mutex<Option<Waker>>>) {
        if let Ok(slot) = waker.lock()
            && let Some(waker) = slot.as_ref()
        {
            waker.wake_by_ref();
        }
    }

    fn connect_daemon(runtime: TokioRuntime) -> Option<Self> {
        if !vmux_profile::ServicePaths::current().socket().exists() {
            return None;
        }
        let connection = vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .block_on(async {
                let conn =
                    tokio::time::timeout(Duration::from_millis(120), ServiceConnection::connect())
                        .await
                        .ok()?
                        .ok()?;
                let probed = tokio::time::timeout(Duration::from_millis(200), async {
                    conn.send(&ClientMessage::ListProcesses).await.ok()?;
                    conn.recv().await.ok()?
                })
                .await
                .ok()
                .flatten()?;
                let _ = probed;
                Some(Arc::new(conn))
            })?;
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<ClientMessage>();
        let (msg_tx, msg_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let disconnected = Arc::new(AtomicBool::new(false));
        let read_conn = Arc::clone(&connection);
        let read_disconnected = Arc::clone(&disconnected);
        let read_waker = Arc::clone(&waker);
        let reader = vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .spawn(async move {
                while let Ok(Some(message)) = read_conn.recv().await {
                    if msg_tx.send(message).is_err() {
                        break;
                    }
                    Self::notify(&read_waker);
                }
                read_disconnected.store(true, Ordering::Release);
                Self::notify(&read_waker);
            });
        let write_conn = Arc::clone(&connection);
        let write_disconnected = Arc::clone(&disconnected);
        let write_waker = Arc::clone(&waker);
        let writer = vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .spawn(async move {
                while let Some(message) = cmd_rx.recv().await {
                    if write_conn.send(&message).await.is_err() {
                        write_disconnected.store(true, Ordering::Release);
                        Self::notify(&write_waker);
                        break;
                    }
                }
            });
        Some(Self {
            is_daemon: true,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            waker,
            stop: Arc::new(AtomicBool::new(false)),
            disconnected,
            reader: Mutex::new(Some(reader)),
            driver: Mutex::new(Some(writer)),
            worker: Mutex::new(None),
            _runtime: runtime,
        })
    }

    fn start_embedded(runtime: TokioRuntime) -> Result<Self, String> {
        let (wake_tx, wake_rx) = tokio_mpsc::unbounded_channel::<()>();
        let (process_runtime, bundle) = ProcessRuntime::new(wake_tx.clone());
        let (cmd_tx, cmd_rx) = tokio_mpsc::unbounded_channel::<ClientMessage>();
        let (raw_tx, mut raw_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let (msg_tx, msg_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let stop = Arc::new(AtomicBool::new(false));
        let (worker, registered_protocols) = Self::spawn_embedded_worker(
            runtime.clone(),
            Arc::clone(&stop),
            wake_tx,
            wake_rx,
            process_runtime.clone(),
            bundle,
        )?;
        let forward_waker = Arc::clone(&waker);
        vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .spawn(async move {
                while let Some(message) = raw_rx.recv().await {
                    if msg_tx.send(message).is_err() {
                        break;
                    }
                    Self::notify(&forward_waker);
                }
            });
        let driver = Self::spawn_embedded_bridge(
            runtime.clone(),
            Arc::clone(&stop),
            process_runtime,
            registered_protocols,
            cmd_rx,
            raw_tx,
        );
        Ok(Self {
            is_daemon: false,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            waker,
            stop,
            disconnected: Arc::new(AtomicBool::new(false)),
            reader: Mutex::new(None),
            driver: Mutex::new(Some(driver)),
            worker: Mutex::new(Some(worker)),
            _runtime: runtime,
        })
    }

    fn spawn_embedded_worker(
        runtime: TokioRuntime,
        stop: Arc<AtomicBool>,
        wake_tx: tokio_mpsc::UnboundedSender<()>,
        mut wake_rx: tokio_mpsc::UnboundedReceiver<()>,
        process_runtime: ProcessRuntime,
        bundle: impl bevy::prelude::Bundle,
    ) -> Result<(JoinHandle<()>, ProtocolList), String> {
        let (proto_tx, proto_rx) = tokio::sync::oneshot::channel::<ProtocolList>();
        let handle = vmux_ecs::TokioRuntimeOps(&runtime).handle().clone();
        let worker = vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .spawn_blocking(move || {
                let mut app = App::new();
                app.add_plugins((ProcessPlugin, AcpServicePlugin));
                let server = app
                    .world_mut()
                    .spawn((
                        Executor(handle.clone()),
                        Wake(wake_tx),
                        ProcessRuntimeHandle(process_runtime),
                        Operations(Arc::new(EmbeddedOperations::default())),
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
        let protocols = vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .block_on(proto_rx)
            .unwrap_or_default();
        Ok((worker, protocols))
    }

    fn spawn_embedded_bridge(
        runtime: TokioRuntime,
        stop: Arc<AtomicBool>,
        process_runtime: ProcessRuntime,
        registered_protocols: ProtocolList,
        mut cmd_rx: tokio_mpsc::UnboundedReceiver<ClientMessage>,
        raw_tx: tokio_mpsc::UnboundedSender<ServiceMessage>,
    ) -> JoinHandle<()> {
        vmux_ecs::TokioRuntimeOps(&runtime)
            .handle()
            .spawn(async move {
                let process_service = ProcessService::new(process_runtime.clone());
                let mut connections: Vec<Box<dyn ServiceProtocolConnection>> = registered_protocols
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
