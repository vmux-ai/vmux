use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc as std_mpsc};
use std::task::Waker;
use std::thread;
use std::time::Duration;

use bevy::prelude::App;
use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;
use vmux_acp::AcpServicePlugin;
use vmux_api::protocol::{
    AgentCommandResult, AgentRequest, AgentRequestId, AgentTuiWindowOpen, ClientMessage, ProcessId,
    ServiceMessage,
};
use vmux_api::session::ClientOpId;
use vmux_ecs::service::{Executor, Operations, Protocols, Remote, Wake};
use vmux_process::{ProcessPlugin, ProcessRuntime, ProcessService};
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
    cmd_tx: Mutex<Option<std_mpsc::Sender<ClientMessage>>>,
    msg_rx: Mutex<tokio_mpsc::UnboundedReceiver<ServiceMessage>>,
    waker: Arc<Mutex<Option<Waker>>>,
    stop: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
    driver: Mutex<Option<thread::JoinHandle<()>>>,
    worker: Mutex<Option<thread::JoinHandle<()>>>,
    _runtime: Arc<Runtime>,
}

impl Drop for ServiceDriver {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            tx.take();
        }
        if let Ok(mut handle) = self.driver.lock()
            && let Some(driver) = handle.take()
        {
            let _ = driver.join();
        }
        self.stop.store(true, Ordering::Release);
        if let Ok(mut handle) = self.worker.lock()
            && let Some(worker) = handle.take()
        {
            let _ = worker.join();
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
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let payload = AgentTuiWindowOpen {
            cwd: Some(cwd.to_string_lossy().into_owned()),
            theme: theme.map(|preset| preset.id().to_owned()),
        };
        let request_id = AgentRequestId::new();
        runtime.block_on(async move {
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
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?,
        );
        if prefer_daemon && let Some(driver) = Self::connect_daemon(Arc::clone(&runtime)) {
            return Ok(driver);
        }
        Self::start_embedded(runtime)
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

    fn connect_daemon(runtime: Arc<Runtime>) -> Option<Self> {
        if !vmux_profile::ServicePaths::current().socket().exists() {
            return None;
        }
        let (tx, rx) = std_mpsc::channel();
        let rt = Arc::clone(&runtime);
        let _ = thread::Builder::new()
            .name("vmux-tui-connect".into())
            .spawn(move || {
                let result = rt.block_on(ServiceConnection::connect());
                let _ = tx.send(result);
            });
        let connection = match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(Ok(conn)) => Arc::new(conn),
            _ => return None,
        };
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<ClientMessage>();
        let (msg_tx, msg_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let disconnected = Arc::new(AtomicBool::new(false));
        let read_conn = Arc::clone(&connection);
        let read_rt = Arc::clone(&runtime);
        let read_disconnected = Arc::clone(&disconnected);
        let read_waker = Arc::clone(&waker);
        let _ = thread::Builder::new()
            .name("vmux-tui-read".into())
            .spawn(move || {
                read_rt.block_on(async move {
                    while let Ok(Some(message)) = read_conn.recv().await {
                        if msg_tx.send(message).is_err() {
                            break;
                        }
                        Self::notify(&read_waker);
                    }
                    read_disconnected.store(true, Ordering::Release);
                    Self::notify(&read_waker);
                });
            });
        let write_conn = Arc::clone(&connection);
        let write_rt = Arc::clone(&runtime);
        let write_disconnected = Arc::clone(&disconnected);
        let write_waker = Arc::clone(&waker);
        let _ = thread::Builder::new()
            .name("vmux-tui-write".into())
            .spawn(move || {
                write_rt.block_on(async move {
                    while let Ok(message) = cmd_rx.recv() {
                        if write_conn.send(&message).await.is_err() {
                            write_disconnected.store(true, Ordering::Release);
                            Self::notify(&write_waker);
                            break;
                        }
                    }
                });
            });
        Some(Self {
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            waker,
            stop: Arc::new(AtomicBool::new(false)),
            disconnected,
            driver: Mutex::new(None),
            worker: Mutex::new(None),
            _runtime: runtime,
        })
    }

    fn start_embedded(runtime: Arc<Runtime>) -> Result<Self, String> {
        let (wake_tx, wake_rx) = tokio_mpsc::unbounded_channel::<()>();
        let (process_runtime, bundle) = ProcessRuntime::new(wake_tx.clone());
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<ClientMessage>();
        let (raw_tx, mut raw_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let (msg_tx, msg_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let waker = Arc::new(Mutex::new(None::<Waker>));
        let stop = Arc::new(AtomicBool::new(false));
        let (worker, registered_protocols) = Self::spawn_embedded_worker(
            Arc::clone(&runtime),
            Arc::clone(&stop),
            wake_tx,
            wake_rx,
            process_runtime.clone(),
            bundle,
        )?;
        let forward_waker = Arc::clone(&waker);
        runtime.spawn(async move {
            while let Some(message) = raw_rx.recv().await {
                if msg_tx.send(message).is_err() {
                    break;
                }
                Self::notify(&forward_waker);
            }
        });
        let driver = Self::spawn_embedded_bridge(
            Arc::clone(&runtime),
            Arc::clone(&stop),
            process_runtime,
            registered_protocols,
            cmd_rx,
            raw_tx,
        );
        let driver = match driver {
            Ok(handle) => handle,
            Err(error) => {
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                return Err(error);
            }
        };
        Ok(Self {
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            waker,
            stop,
            disconnected: Arc::new(AtomicBool::new(false)),
            driver: Mutex::new(Some(driver)),
            worker: Mutex::new(Some(worker)),
            _runtime: runtime,
        })
    }

    fn spawn_embedded_worker(
        runtime: Arc<Runtime>,
        stop: Arc<AtomicBool>,
        wake_tx: tokio_mpsc::UnboundedSender<()>,
        mut wake_rx: tokio_mpsc::UnboundedReceiver<()>,
        process_runtime: ProcessRuntime,
        bundle: impl bevy::prelude::Bundle,
    ) -> Result<(thread::JoinHandle<()>, ProtocolList), String> {
        let (proto_tx, proto_rx) = std_mpsc::channel::<ProtocolList>();
        let worker = thread::Builder::new()
            .name("vmux-tui-process-ecs".into())
            .spawn(move || {
                let mut app = App::new();
                app.add_plugins((ProcessPlugin, AcpServicePlugin));
                let server = app
                    .world_mut()
                    .spawn((
                        Executor(runtime.handle().clone()),
                        Wake(wake_tx),
                        process_runtime,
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
                    match runtime.block_on(async {
                        tokio::time::timeout(Duration::from_millis(16), wake_rx.recv()).await
                    }) {
                        Ok(Some(())) => while wake_rx.try_recv().is_ok() {},
                        Ok(None) => break,
                        Err(_) => {}
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let protocols = proto_rx.recv().unwrap_or_default();
        Ok((worker, protocols))
    }

    fn spawn_embedded_bridge(
        runtime: Arc<Runtime>,
        stop: Arc<AtomicBool>,
        process_runtime: ProcessRuntime,
        registered_protocols: ProtocolList,
        cmd_rx: std_mpsc::Receiver<ClientMessage>,
        raw_tx: tokio_mpsc::UnboundedSender<ServiceMessage>,
    ) -> Result<thread::JoinHandle<()>, String> {
        thread::Builder::new()
            .name("vmux-tui-embedded-bridge".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let process_service = ProcessService::new(process_runtime.clone());
                    let mut connections: Vec<Box<dyn ServiceProtocolConnection>> =
                        registered_protocols
                            .iter()
                            .map(|driver| driver.connect(raw_tx.clone()))
                            .collect();
                    connections.push(process_service.connect(raw_tx));
                    while let Ok(command) = cmd_rx.recv() {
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
                });
            })
            .map_err(|error| error.to_string())
    }
}
