use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use tokio::sync::mpsc as tokio_mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequest, AgentRequestId, AgentTuiWindowOpen,
    ClientMessage, ProcessId, ServiceMessage,
};
use vmux_ecs::TokioRuntime;
use vmux_transport::service::ServiceConnection;

use super::embedded::EmbeddedService;
use crate::theme::ThemePreset;

pub(crate) struct TuiWindowRequest {
    pub(crate) cwd: PathBuf,
    pub(crate) theme: Option<ThemePreset>,
}

impl TuiWindowRequest {
    pub(crate) fn send(self) -> Result<(), String> {
        if !vmux_profile::ServicePaths::current().socket().exists() {
            return Err("Desktop service unavailable".into());
        }
        let anchor = std::env::var("VMUX_PROCESS_ID")
            .ok()
            .and_then(|v| v.parse::<ProcessId>().ok());
        let runtime = TokioRuntime::new();
        let payload = AgentTuiWindowOpen {
            cwd: Some(self.cwd.to_string_lossy().into_owned()),
            theme: self.theme.map(|preset| preset.id().to_owned()),
        };
        let request_id = AgentRequestId::new();
        runtime.handle.block_on(async move {
            let conn =
                tokio::time::timeout(Duration::from_millis(500), ServiceConnection::connect())
                    .await
                    .map_err(|_| "Timed out connecting to Desktop service".to_owned())?
                    .map_err(|error| error.to_string())?;
            conn.send(&ClientMessage::AgentRequest {
                request_id,
                anchor,
                request: AgentRequest::try_from(AgentPayload(&payload))?,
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
}

pub(crate) struct ServiceDriver {
    pub(super) is_daemon: bool,
    pub(super) cmd_tx: Mutex<Option<tokio_mpsc::UnboundedSender<ClientMessage>>>,
    pub(super) msg_rx: Mutex<tokio_mpsc::UnboundedReceiver<ServiceMessage>>,
    pub(super) waker: Arc<Mutex<Option<Waker>>>,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) disconnected: Arc<AtomicBool>,
    pub(super) reader: Mutex<Option<JoinHandle<()>>>,
    pub(super) driver: Mutex<Option<JoinHandle<()>>>,
    pub(super) worker: Mutex<Option<JoinHandle<()>>>,
    pub(super) runtime: TokioRuntime,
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
                self.runtime.handle.block_on(async {
                    let _ = tokio::time::timeout(Duration::from_millis(500), driver).await;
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
            if tokio::runtime::Handle::try_current().is_ok() {
                worker.abort();
            } else {
                let _ = self.runtime.handle.block_on(worker);
            }
        }
    }
}

impl ServiceDriver {
    pub(crate) fn connect(prefer_daemon: bool) -> Result<Self, String> {
        let runtime = TokioRuntime::new();
        if prefer_daemon && let Some(driver) = DaemonConnector(runtime.clone()).connect() {
            return Ok(driver);
        }
        EmbeddedService(runtime).start()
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

    pub(super) fn notify(waker: &Arc<Mutex<Option<Waker>>>) {
        if let Ok(slot) = waker.lock()
            && let Some(waker) = slot.as_ref()
        {
            waker.wake_by_ref();
        }
    }
}

struct DaemonConnector(TokioRuntime);

impl DaemonConnector {
    fn connect(self) -> Option<ServiceDriver> {
        if !vmux_profile::ServicePaths::current().socket().exists() {
            return None;
        }
        let runtime = self.0;
        let connection = runtime.handle.block_on(async {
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
        let reader = runtime.handle.spawn(async move {
            while let Ok(Some(message)) = read_conn.recv().await {
                if msg_tx.send(message).is_err() {
                    break;
                }
                ServiceDriver::notify(&read_waker);
            }
            read_disconnected.store(true, Ordering::Release);
            ServiceDriver::notify(&read_waker);
        });
        let write_conn = Arc::clone(&connection);
        let write_disconnected = Arc::clone(&disconnected);
        let write_waker = Arc::clone(&waker);
        let writer = runtime.handle.spawn(async move {
            while let Some(message) = cmd_rx.recv().await {
                if write_conn.send(&message).await.is_err() {
                    write_disconnected.store(true, Ordering::Release);
                    ServiceDriver::notify(&write_waker);
                    break;
                }
            }
        });
        Some(ServiceDriver {
            is_daemon: true,
            cmd_tx: Mutex::new(Some(cmd_tx)),
            msg_rx: Mutex::new(msg_rx),
            waker,
            stop: Arc::new(AtomicBool::new(false)),
            disconnected,
            reader: Mutex::new(Some(reader)),
            driver: Mutex::new(Some(writer)),
            worker: Mutex::new(None),
            runtime,
        })
    }
}
