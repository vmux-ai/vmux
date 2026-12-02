use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc as std_mpsc};
use std::thread;
use std::time::Duration;

use bevy::prelude::App;
use tokio::runtime::Runtime;
use tokio::sync::mpsc as tokio_mpsc;
use vmux_api::protocol::{
    AgentCommandResult, AgentRequest, AgentRequestId, AgentTuiWindowOpen, ClientMessage, ProcessId,
    ServiceMessage,
};
use vmux_process::{ProcessPlugin, ProcessRuntime, ProcessService};
use vmux_transport::service::{ServiceConnection, ServiceProtocolDriver};

use crate::theme::ThemePreset;

pub(crate) struct ServiceDriver {
    cmd_tx: Mutex<Option<std_mpsc::Sender<ClientMessage>>>,
    msg_rx: Mutex<tokio_mpsc::UnboundedReceiver<ServiceMessage>>,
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

    pub(crate) fn send(&self, message: ClientMessage) {
        if let Ok(tx) = self.cmd_tx.lock()
            && tx
                .as_ref()
                .is_none_or(|sender| sender.send(message).is_err())
        {
            self.disconnected.store(true, Ordering::Release);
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
        let disconnected = Arc::new(AtomicBool::new(false));
        let read_conn = Arc::clone(&connection);
        let read_rt = Arc::clone(&runtime);
        let read_disconnected = Arc::clone(&disconnected);
        let _ = thread::Builder::new()
            .name("vmux-tui-read".into())
            .spawn(move || {
                read_rt.block_on(async move {
                    while let Ok(Some(message)) = read_conn.recv().await {
                        if msg_tx.send(message).is_err() {
                            break;
                        }
                    }
                    read_disconnected.store(true, Ordering::Release);
                });
            });
        let write_conn = Arc::clone(&connection);
        let write_rt = Arc::clone(&runtime);
        let write_disconnected = Arc::clone(&disconnected);
        let _ = thread::Builder::new()
            .name("vmux-tui-write".into())
            .spawn(move || {
                write_rt.block_on(async move {
                    while let Ok(message) = cmd_rx.recv() {
                        if write_conn.send(&message).await.is_err() {
                            write_disconnected.store(true, Ordering::Release);
                            break;
                        }
                    }
                });
            });
        Some(Self {
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            stop: Arc::new(AtomicBool::new(false)),
            disconnected,
            driver: Mutex::new(None),
            worker: Mutex::new(None),
            _runtime: runtime,
        })
    }

    fn start_embedded(runtime: Arc<Runtime>) -> Result<Self, String> {
        let (wake_tx, mut wake_rx) = tokio_mpsc::unbounded_channel::<()>();
        let (process_runtime, bundle) = ProcessRuntime::new(wake_tx);
        let (cmd_tx, cmd_rx) = std_mpsc::channel::<ClientMessage>();
        let (msg_tx, msg_rx) = tokio_mpsc::unbounded_channel::<ServiceMessage>();
        let stop = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stop);
        let worker_rt = Arc::clone(&runtime);
        let worker = thread::Builder::new()
            .name("vmux-tui-process-ecs".into())
            .spawn(move || {
                let mut app = App::new();
                app.add_plugins(ProcessPlugin);
                app.world_mut().spawn(bundle);
                app.finish();
                app.cleanup();
                while !worker_stop.load(Ordering::Acquire) {
                    app.update();
                    match worker_rt.block_on(async {
                        tokio::time::timeout(Duration::from_millis(16), wake_rx.recv()).await
                    }) {
                        Ok(Some(())) => while wake_rx.try_recv().is_ok() {},
                        Ok(None) => break,
                        Err(_) => {}
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        let driver_rt = Arc::clone(&runtime);
        let bridge_stop = Arc::clone(&stop);
        let driver = match thread::Builder::new()
            .name("vmux-tui-embedded-bridge".into())
            .spawn(move || {
                driver_rt.block_on(async move {
                    let service = ProcessService::new(process_runtime.clone());
                    let mut connection = service.connect(msg_tx);
                    while let Ok(command) = cmd_rx.recv() {
                        let _ = connection.dispatch(command).await;
                    }
                    connection.disconnect().await;
                    let _ = process_runtime.shutdown().await;
                    bridge_stop.store(true, Ordering::Release);
                });
            }) {
            Ok(handle) => handle,
            Err(error) => {
                stop.store(true, Ordering::Release);
                let _ = worker.join();
                return Err(error.to_string());
            }
        };
        Ok(Self {
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            stop,
            disconnected: Arc::new(AtomicBool::new(false)),
            driver: Mutex::new(Some(driver)),
            worker: Mutex::new(Some(worker)),
            _runtime: runtime,
        })
    }
}
