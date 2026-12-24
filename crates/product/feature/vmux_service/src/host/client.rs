use crate::platform::{Host, ServicePlatform};
use crate::{DaemonBinary, DaemonIdentity, ServicePaths};
use bevy_ecs::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_profile::driver::service::ServiceRuntimeFiles;
use vmux_transport::service::{ServiceCodec, ServiceConnection};

use super::supervisor::RunningDaemon;

#[derive(Component)]
pub(super) struct ServiceClient(pub(super) ServiceHandle);

pub(super) struct ServiceDrain {
    pub(super) messages: Vec<ServiceMessage>,
    pub(super) disconnected: bool,
    pub(super) capped: bool,
}

struct ServiceIdentityCheck<'a> {
    paths: &'a ServicePaths,
    sock: &'a std::path::Path,
    pid: i32,
}

impl ServiceIdentityCheck<'_> {
    fn matches_current(&self) -> bool {
        let current_identity = match DaemonBinary::current()
            .and_then(|daemon| DaemonIdentity::try_from(daemon.0.as_path()))
        {
            Ok(identity) => identity,
            Err(e) => {
                tracing::error!(error = %e, "failed to identify current executable");
                ServiceRuntimeFiles::remove(self.paths);
                return false;
            }
        };
        let service_identity =
            match crate::storage::service::ServiceFs(&self.paths.identity()).read_to_string() {
                Ok(identity) => DaemonIdentity::recorded(&identity),
                Err(_) => {
                    tracing::warn!("service identity missing, cleaning up");
                    ServiceRuntimeFiles::remove(self.paths);
                    return false;
                }
            };
        if !service_identity.matches(&current_identity) {
            tracing::warn!(
                pid = self.pid,
                "service identity mismatch, replacing running daemon"
            );
            let outcome = RunningDaemon::new(self.pid).replace(|| {
                let mut stream = Host::connect_local(self.sock)?;
                Host::set_local_write_timeout(
                    &stream,
                    Some(std::time::Duration::from_millis(500)),
                )?;
                ServiceCodec::write_client_blocking(&mut stream, &ClientMessage::Shutdown)
            });
            tracing::info!(?outcome, "replaced running daemon");
            ServiceRuntimeFiles::remove(self.paths);
            return false;
        }
        true
    }
}

pub(super) struct ServiceHandle {
    cmd_tx: tokio::sync::mpsc::UnboundedSender<ClientMessage>,
    msg_rx: std::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<ServiceMessage>>,
    notifier: ServiceNotifier,
    _runtime: vmux_ecs::TokioRuntime,
}

pub(super) type ServiceWake = Waker;

#[derive(Clone)]
struct ServiceNotifier {
    wake: Option<ServiceWake>,
    pending: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
}

impl ServiceNotifier {
    fn new(wake: Option<ServiceWake>) -> Self {
        Self {
            wake,
            pending: Arc::new(AtomicBool::new(false)),
            disconnected: Arc::new(AtomicBool::new(false)),
        }
    }

    #[cfg(test)]
    fn disconnected() -> Self {
        Self {
            wake: None,
            pending: Arc::new(AtomicBool::new(false)),
            disconnected: Arc::new(AtomicBool::new(true)),
        }
    }

    #[allow(clippy::result_large_err)]
    fn forward(
        &self,
        sender: &tokio::sync::mpsc::UnboundedSender<ServiceMessage>,
        message: ServiceMessage,
    ) -> Result<(), tokio::sync::mpsc::error::SendError<ServiceMessage>> {
        sender.send(message)?;
        self.wake();
        Ok(())
    }

    fn disconnect(&self) {
        self.disconnected.store(true, Ordering::Release);
        self.wake();
    }

    fn clear_pending(&self) {
        self.pending.store(false, Ordering::Release);
    }

    fn take_disconnected(&self) -> bool {
        self.disconnected.swap(false, Ordering::AcqRel)
    }

    #[cfg(test)]
    fn drained(&self) -> bool {
        self.clear_pending();
        self.take_disconnected()
    }

    fn wake(&self) {
        if let Some(wake) = &self.wake
            && !self.pending.swap(true, Ordering::AcqRel)
        {
            wake.wake_by_ref();
        }
    }
}

#[allow(clippy::result_large_err)]
impl ServiceHandle {
    const MAX_MESSAGES_PER_DRAIN: usize = 128;

    pub(super) fn connect(wake: Option<ServiceWake>) -> Option<Self> {
        if !Self::service_running() {
            return None;
        }

        let runtime = vmux_ecs::TokioRuntime::new();
        let handle = &runtime.handle;

        let connection = match handle.block_on(async {
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                ServiceConnection::connect(),
            )
            .await
        }) {
            Ok(Ok(connection)) => Arc::new(connection),
            Ok(Err(error)) => {
                tracing::error!(%error, "service connect failed");
                return None;
            }
            Err(_) => {
                tracing::error!("service connect timed out");
                return None;
            }
        };

        let (command_sender, mut command_receiver) =
            tokio::sync::mpsc::unbounded_channel::<ClientMessage>();
        let (message_sender, message_receiver) =
            tokio::sync::mpsc::unbounded_channel::<ServiceMessage>();
        let notifier = ServiceNotifier::new(wake);

        let read_connection = Arc::clone(&connection);
        let reader_notifier = notifier.clone();
        handle.spawn(async move {
            loop {
                match read_connection.recv().await {
                    Ok(Some(message)) => {
                        if reader_notifier.forward(&message_sender, message).is_err() {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
            reader_notifier.disconnect();
        });

        let writer_notifier = notifier.clone();
        handle.spawn(async move {
            while let Some(message) = command_receiver.recv().await {
                if connection.send(&message).await.is_err() {
                    writer_notifier.disconnect();
                    break;
                }
            }
        });

        Some(Self {
            cmd_tx: command_sender,
            msg_rx: std::sync::Mutex::new(message_receiver),
            notifier,
            _runtime: runtime,
        })
    }

    pub(super) fn service_running() -> bool {
        let paths = ServicePaths::current();
        let sock = paths.socket();
        if !sock.exists() || !DaemonLockProbe(&paths).is_live() {
            return false;
        }
        let pid_str = match crate::storage::service::ServiceFs(&paths.pid()).read_to_string() {
            Ok(s) => s,
            Err(_) => {
                tracing::warn!("socket exists but no PID file, cleaning up");
                ServiceRuntimeFiles::remove(&paths);
                return false;
            }
        };
        let Ok(pid) = pid_str.trim().parse::<i32>() else {
            tracing::warn!(pid_file = ?pid_str.trim(), "invalid PID file content");
            ServiceRuntimeFiles::remove(&paths);
            return false;
        };
        if !RunningDaemon::new(pid).is_alive() {
            tracing::warn!(pid, "stale or invalid service — cleaning up");
            ServiceRuntimeFiles::remove(&paths);
            return false;
        }

        ServiceIdentityCheck {
            paths: &paths,
            sock: &sock,
            pid,
        }
        .matches_current()
    }

    pub(super) fn send(&self, msg: ClientMessage) -> bool {
        self.cmd_tx.send(msg).is_ok()
    }

    pub(super) fn drain_with_status(&self) -> ServiceDrain {
        let mut rx = self.msg_rx.lock().unwrap();
        self.notifier.clear_pending();
        ServiceDrain::read_with(&mut rx, || self.notifier.take_disconnected())
    }

    #[cfg(test)]
    pub(crate) fn disconnected() -> Self {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        drop(cmd_rx);
        let (_msg_tx, msg_rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            cmd_tx,
            msg_rx: std::sync::Mutex::new(msg_rx),
            notifier: ServiceNotifier::disconnected(),
            _runtime: vmux_ecs::TokioRuntime::new(),
        }
    }
}

struct DaemonLockProbe<'a>(&'a ServicePaths);

impl DaemonLockProbe<'_> {
    fn is_live(&self) -> bool {
        match crate::storage::service::ServiceFs(&self.0.daemon_lock()).open_nonblocking_lock() {
            Ok(None) => {
                tracing::warn!("socket exists but daemon lock is absent — cleaning up");
                ServiceRuntimeFiles::remove(self.0);
                false
            }
            Ok(Some(lock)) => {
                if crate::storage::service::ServiceLockFile(&lock)
                    .try_lock_and_unlock()
                    .unwrap_or(false)
                {
                    tracing::warn!("socket exists but daemon lock is unheld — cleaning up");
                    ServiceRuntimeFiles::remove(self.0);
                    false
                } else {
                    true
                }
            }
            Err(_) => true,
        }
    }
}

impl ServiceDrain {
    fn read_with(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<ServiceMessage>,
        take_disconnected: impl FnOnce() -> bool,
    ) -> Self {
        let mut messages = Vec::with_capacity(ServiceHandle::MAX_MESSAGES_PER_DRAIN);
        for _ in 0..ServiceHandle::MAX_MESSAGES_PER_DRAIN {
            let Ok(message) = rx.try_recv() else {
                return Self {
                    messages,
                    disconnected: take_disconnected(),
                    capped: false,
                };
            };
            messages.push(message);
        }
        Self {
            messages,
            disconnected: false,
            capped: true,
        }
    }

    #[cfg(test)]
    fn read(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<ServiceMessage>,
        disconnected: bool,
    ) -> Self {
        Self::read_with(rx, || disconnected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct CountingWake(AtomicUsize);

    impl std::task::Wake for CountingWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn forwarding_burst_wakes_consumer_once_until_drain() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let wakes = Arc::new(CountingWake(AtomicUsize::new(0)));
        let wake = Waker::from(Arc::clone(&wakes));
        let notifier = ServiceNotifier::new(Some(wake));

        notifier
            .forward(
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            )
            .expect("message should forward");
        notifier
            .forward(
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            )
            .expect("message should forward");

        assert!(matches!(
            rx.try_recv(),
            Ok(ServiceMessage::ProcessList { processes }) if processes.is_empty()
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(ServiceMessage::ProcessList { processes }) if processes.is_empty()
        ));
        assert_eq!(wakes.0.load(Ordering::Relaxed), 1);

        assert!(!notifier.drained());
        notifier
            .forward(
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            )
            .expect("message should forward");

        assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn service_message_drain_leaves_excess_messages_for_later_frames() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for _ in 0..=ServiceHandle::MAX_MESSAGES_PER_DRAIN {
            tx.send(ServiceMessage::ProcessList {
                processes: Vec::new(),
            })
            .expect("service message should queue");
        }

        let drained = ServiceDrain::read(&mut rx, false);

        assert_eq!(
            drained.messages.len(),
            ServiceHandle::MAX_MESSAGES_PER_DRAIN
        );
        assert!(
            drained.capped,
            "hitting the cap must report capped so the caller re-wakes"
        );
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn service_message_drain_reports_not_capped_when_drained_dry() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for _ in 0..3 {
            tx.send(ServiceMessage::ProcessList {
                processes: Vec::new(),
            })
            .expect("service message should queue");
        }

        let drained = ServiceDrain::read(&mut rx, false);

        assert_eq!(drained.messages.len(), 3);
        assert!(!drained.disconnected);
        assert!(!drained.capped);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn service_message_drain_reports_disconnect() {
        let (_tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let drained = ServiceDrain::read(&mut rx, true);

        assert!(drained.messages.is_empty());
        assert!(drained.disconnected);
        assert!(!drained.capped);
    }

    #[test]
    fn capped_drain_delivers_all_buffered_messages_before_reporting_disconnect() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let notifier = ServiceNotifier::new(None);
        let total = ServiceHandle::MAX_MESSAGES_PER_DRAIN + 10;
        for _ in 0..total {
            notifier
                .forward(
                    &tx,
                    ServiceMessage::ProcessList {
                        processes: Vec::new(),
                    },
                )
                .expect("service message should queue");
        }
        drop(tx);
        notifier.disconnect();

        let first = ServiceDrain::read_with(&mut rx, || notifier.take_disconnected());
        assert_eq!(first.messages.len(), ServiceHandle::MAX_MESSAGES_PER_DRAIN);
        assert!(first.capped);
        assert!(!first.disconnected);

        let second = ServiceDrain::read_with(&mut rx, || notifier.take_disconnected());
        assert_eq!(second.messages.len(), 10);
        assert!(!second.capped);
        assert!(second.disconnected);
    }
}
