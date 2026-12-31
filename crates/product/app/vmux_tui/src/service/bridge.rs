use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;
use tokio::time;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequest, AgentRequestId, AgentTuiWindowOpen,
    ClientMessage, ProcessId, ServiceMessage,
};
use vmux_ecs::AsyncRuntime;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_transport::service::{ServiceConnect, ServiceConnectionRecv, ServiceConnectionSend};

use super::embedded::EmbeddedService;
use crate::theme::ThemePreset;

pub(crate) struct TuiWindowRequest {
    pub(crate) cwd: PathBuf,
    pub(crate) theme: Option<ThemePreset>,
    pub(crate) anchor: Option<ProcessId>,
}

impl TryFrom<TuiWindowRequest> for () {
    type Error = String;

    fn try_from(request: TuiWindowRequest) -> Result<Self, String> {
        let socket = vmux_profile::ServicePaths::current().socket();
        if !socket.exists() {
            return Err("Desktop service unavailable".into());
        }
        let anchor = request.anchor;
        let runtime = AsyncRuntime::new();
        let payload = AgentTuiWindowOpen {
            cwd: Some(request.cwd.to_string_lossy().into_owned()),
            theme: request.theme.map(|preset| preset.as_ref().to_owned()),
        };
        let request_id = AgentRequestId::default();
        runtime.handle.block_on(async move {
            let conn = time::timeout(Duration::from_millis(500), ServiceConnect(&socket))
                .await
                .map_err(|_| "Timed out connecting to Desktop service".to_owned())?
                .map_err(|error| error.to_string())?;
            ServiceConnectionSend {
                connection: &conn,
                message: &ClientMessage::AgentRequest {
                    request_id,
                    anchor,
                    request: AgentRequest::try_from(AgentPayload(&payload))?,
                },
            }
            .await
            .map_err(|error| error.to_string())?;
            let reply = time::timeout(Duration::from_millis(1500), async {
                while let Ok(Some(message)) = ServiceConnectionRecv(&conn).await {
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
}

pub(crate) struct ServiceDriver {
    pub(super) is_daemon: bool,
    pub(super) cmd_tx: Mutex<Option<tokio_mpsc::UnboundedSender<ClientMessage>>>,
    pub(super) msg_tx: ChannelSender<Option<ServiceMessage>>,
    pub(super) msg_rx: AsyncChannel<Option<ServiceMessage>>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) disconnected: Arc<AtomicBool>,
    pub(super) reader: Mutex<Option<JoinHandle<()>>>,
    pub(super) driver: Mutex<Option<JoinHandle<()>>>,
    pub(super) worker: Mutex<Option<JoinHandle<()>>>,
    pub(super) runtime: AsyncRuntime,
}

impl Drop for ServiceDriver {
    fn drop(&mut self) {
        if let Ok(mut tx) = self.cmd_tx.lock() {
            tx.take();
        }
        if let Ok(mut handle) = self.driver.lock()
            && let Some(driver) = handle.take()
        {
            if Handle::try_current().is_ok() {
                driver.abort();
            } else if self.is_daemon {
                self.runtime.handle.block_on(async {
                    let _ = time::timeout(Duration::from_millis(500), driver).await;
                });
            } else {
                let _ = self.runtime.handle.block_on(driver);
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
            if Handle::try_current().is_ok() {
                worker.abort();
            } else {
                let _ = self.runtime.handle.block_on(worker);
            }
        }
    }
}

impl TryFrom<bool> for ServiceDriver {
    type Error = String;

    fn try_from(prefer_daemon: bool) -> Result<Self, String> {
        let runtime = AsyncRuntime::new();
        if prefer_daemon
            && let Some(driver) = Option::<Self>::from(DaemonConnector(runtime.clone()))
        {
            return Ok(driver);
        }
        Self::try_from(EmbeddedService(runtime))
    }
}

struct DaemonConnector(AsyncRuntime);

impl From<DaemonConnector> for Option<ServiceDriver> {
    fn from(connector: DaemonConnector) -> Self {
        let socket = vmux_profile::ServicePaths::current().socket();
        if !socket.exists() {
            return None;
        }
        let runtime = connector.0;
        let connection = runtime.handle.block_on(async {
            let conn = time::timeout(Duration::from_millis(120), ServiceConnect(&socket))
                .await
                .ok()?
                .ok()?;
            let probed = time::timeout(Duration::from_millis(200), async {
                ServiceConnectionSend {
                    connection: &conn,
                    message: &ClientMessage::ListProcesses,
                }
                .await
                .ok()?;
                ServiceConnectionRecv(&conn).await.ok()?
            })
            .await
            .ok()
            .flatten()?;
            let _ = probed;
            Some(Arc::new(conn))
        })?;
        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<ClientMessage>();
        let (msg_tx, msg_rx) = ChannelSender::<Option<ServiceMessage>>::unbounded();
        let disconnected = Arc::new(AtomicBool::new(false));
        let read_conn = Arc::clone(&connection);
        let read_disconnected = Arc::clone(&disconnected);
        let read_msg_tx = msg_tx.clone();
        let reader = runtime.handle.spawn(async move {
            while let Ok(Some(message)) = ServiceConnectionRecv(&read_conn).await {
                if read_msg_tx.send(Some(message)).is_err() {
                    break;
                }
            }
            read_disconnected.store(true, Ordering::Release);
            let _ = read_msg_tx.send(None);
        });
        let write_conn = Arc::clone(&connection);
        let write_disconnected = Arc::clone(&disconnected);
        let write_msg_tx = msg_tx.clone();
        let writer = runtime.handle.spawn(async move {
            while let Some(message) = cmd_rx.recv().await {
                if (ServiceConnectionSend {
                    connection: &write_conn,
                    message: &message,
                })
                .await
                .is_err()
                {
                    write_disconnected.store(true, Ordering::Release);
                    let _ = write_msg_tx.send(None);
                    break;
                }
            }
        });
        Some(ServiceDriver {
            is_daemon: true,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_tx,
            msg_rx,
            stop: Arc::new(AtomicBool::new(false)),
            disconnected,
            reader: Mutex::new(Some(reader)),
            driver: Mutex::new(Some(writer)),
            worker: Mutex::new(None),
            runtime,
        })
    }
}
