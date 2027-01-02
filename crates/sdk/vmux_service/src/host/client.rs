use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Waker;
use std::time::Duration;

use bevy_ecs::prelude::*;
use tokio::sync::mpsc;
use tokio::time;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_profile::driver::service::ServiceRuntimeFiles;
use vmux_transport::service::{
    ServiceClientBlockingWrite, ServiceCodec, ServiceConnect, ServiceConnectionRecv,
    ServiceConnectionSend,
};

use super::supervisor::{ReplaceOutcome, RunningDaemon};
use crate::platform::{ConnectedLocalStream, LocalWriteTimeout};
use crate::storage::service::{ServiceFs, ServiceLockFile};
use crate::{DaemonBinary, DaemonIdentity, ServicePaths};

const MAX_MESSAGES_PER_DRAIN: usize = 128;

#[derive(Component)]
pub(super) struct ServiceClient(pub(super) ServiceHandle);

pub(super) struct ServiceDrain {
    pub(super) messages: Vec<ServiceMessage>,
    pub(super) disconnected: bool,
    pub(super) capped: bool,
}

struct ServiceIdentityCheck<'a> {
    paths: &'a ServicePaths,
    sock: &'a Path,
    pid: i32,
}

struct ServiceIdentityMatches(bool);

impl From<ServiceIdentityCheck<'_>> for ServiceIdentityMatches {
    fn from(check: ServiceIdentityCheck<'_>) -> Self {
        let current_identity = match DaemonBinary::try_from(())
            .and_then(|daemon| DaemonIdentity::try_from(daemon.0.as_path()))
        {
            Ok(identity) => identity,
            Err(e) => {
                tracing::error!(error = %e, "failed to identify current executable");
                let _ = ServiceRuntimeFiles::from(check.paths);
                return Self(false);
            }
        };
        let service_identity = match String::try_from(ServiceFs(&check.paths.identity)) {
            Ok(identity) => DaemonIdentity::from(identity.as_str()),
            Err(_) => {
                tracing::warn!("service identity missing, cleaning up");
                let _ = ServiceRuntimeFiles::from(check.paths);
                return Self(false);
            }
        };
        if service_identity != current_identity {
            tracing::warn!(
                pid = check.pid,
                "service identity mismatch, replacing running daemon"
            );
            let daemon = RunningDaemon(check.pid);
            let outcome = ReplaceOutcome::from((&daemon, || {
                let mut stream = ConnectedLocalStream::try_from(check.sock)?.0;
                let _ = LocalWriteTimeout::try_from((&stream, Some(Duration::from_millis(500))))?;
                let _ = ServiceClientBlockingWrite::try_from((
                    ServiceCodec::default(),
                    &mut stream,
                    &ClientMessage::Shutdown,
                ))?;
                Ok(())
            }));
            tracing::info!(?outcome, "replaced running daemon");
            let _ = ServiceRuntimeFiles::from(check.paths);
            return Self(false);
        }
        Self(true)
    }
}

pub(super) struct ServiceHandle {
    pub(super) cmd_tx: mpsc::UnboundedSender<ClientMessage>,
    msg_rx: Mutex<mpsc::UnboundedReceiver<ServiceMessage>>,
    notifier: ServiceNotifier,
    _runtime: vmux_ecs::AsyncRuntime,
}

pub(super) type ServiceWake = Waker;

#[derive(Clone)]
struct ServiceNotifier {
    wake: Option<ServiceWake>,
    pending: Arc<AtomicBool>,
    disconnected: Arc<AtomicBool>,
}

impl From<Option<ServiceWake>> for ServiceNotifier {
    fn from(wake: Option<ServiceWake>) -> Self {
        Self {
            wake,
            pending: Arc::new(AtomicBool::new(false)),
            disconnected: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct NotifierWoke;

impl From<&ServiceNotifier> for NotifierWoke {
    fn from(notifier: &ServiceNotifier) -> Self {
        if let Some(wake) = &notifier.wake
            && !notifier.pending.swap(true, Ordering::AcqRel)
        {
            wake.wake_by_ref();
        }
        Self
    }
}

struct NotifierDisconnected;

impl From<&ServiceNotifier> for NotifierDisconnected {
    fn from(notifier: &ServiceNotifier) -> Self {
        notifier.disconnected.store(true, Ordering::Release);
        let _ = NotifierWoke::from(notifier);
        Self
    }
}

struct NotifierForwarded(bool);

impl
    From<(
        &ServiceNotifier,
        &mpsc::UnboundedSender<ServiceMessage>,
        ServiceMessage,
    )> for NotifierForwarded
{
    fn from(
        (notifier, sender, message): (
            &ServiceNotifier,
            &mpsc::UnboundedSender<ServiceMessage>,
            ServiceMessage,
        ),
    ) -> Self {
        if sender.send(message).is_err() {
            return Self(false);
        }
        let _ = NotifierWoke::from(notifier);
        Self(true)
    }
}

#[cfg(test)]
impl ServiceNotifier {
    fn disconnected() -> Self {
        Self {
            wake: None,
            pending: Arc::new(AtomicBool::new(false)),
            disconnected: Arc::new(AtomicBool::new(true)),
        }
    }

    fn drained(&self) -> bool {
        self.pending.store(false, Ordering::Release);
        self.disconnected.swap(false, Ordering::AcqRel)
    }
}

pub(super) struct ServiceRunning(pub(super) bool);

impl From<()> for ServiceRunning {
    fn from((): ()) -> Self {
        let paths = ServicePaths::from(());
        let sock = paths.socket.clone();
        if !sock.exists() || !DaemonLockLive::from(DaemonLockProbe(&paths)).0 {
            return Self(false);
        }
        let pid_str = match String::try_from(ServiceFs(&paths.pid)) {
            Ok(s) => s,
            Err(_) => {
                tracing::warn!("socket exists but no PID file, cleaning up");
                let _ = ServiceRuntimeFiles::from(&paths);
                return Self(false);
            }
        };
        let Ok(pid) = pid_str.trim().parse::<i32>() else {
            tracing::warn!(pid_file = ?pid_str.trim(), "invalid PID file content");
            let _ = ServiceRuntimeFiles::from(&paths);
            return Self(false);
        };
        if !bool::from(&RunningDaemon(pid)) {
            tracing::warn!(pid, "stale or invalid service — cleaning up");
            let _ = ServiceRuntimeFiles::from(&paths);
            return Self(false);
        }

        Self(
            ServiceIdentityMatches::from(ServiceIdentityCheck {
                paths: &paths,
                sock: &sock,
                pid,
            })
            .0,
        )
    }
}

pub(super) struct ConnectedServiceHandle(pub(super) Option<ServiceHandle>);

impl From<Option<ServiceWake>> for ConnectedServiceHandle {
    fn from(wake: Option<ServiceWake>) -> Self {
        if !ServiceRunning::from(()).0 {
            return Self(None);
        }

        let runtime = vmux_ecs::AsyncRuntime::new();
        let handle = &runtime.handle;

        let socket = ServicePaths::from(()).socket;
        let connection = match handle.block_on(async {
            time::timeout(Duration::from_secs(2), ServiceConnect(&socket)).await
        }) {
            Ok(Ok(connection)) => Arc::new(connection),
            Ok(Err(error)) => {
                tracing::error!(%error, "service connect failed");
                return Self(None);
            }
            Err(_) => {
                tracing::error!("service connect timed out");
                return Self(None);
            }
        };

        let (command_sender, mut command_receiver) = mpsc::unbounded_channel::<ClientMessage>();
        let (message_sender, message_receiver) = mpsc::unbounded_channel::<ServiceMessage>();
        let notifier = ServiceNotifier::from(wake);

        let read_connection = Arc::clone(&connection);
        let reader_notifier = notifier.clone();
        handle.spawn(async move {
            loop {
                match ServiceConnectionRecv(&read_connection).await {
                    Ok(Some(message)) => {
                        if !NotifierForwarded::from((&reader_notifier, &message_sender, message)).0
                        {
                            break;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
            let _ = NotifierDisconnected::from(&reader_notifier);
        });

        let writer_notifier = notifier.clone();
        handle.spawn(async move {
            while let Some(message) = command_receiver.recv().await {
                if (ServiceConnectionSend {
                    connection: &connection,
                    message: &message,
                })
                .await
                .is_err()
                {
                    let _ = NotifierDisconnected::from(&writer_notifier);
                    break;
                }
            }
        });

        Self(Some(ServiceHandle {
            cmd_tx: command_sender,
            msg_rx: Mutex::new(message_receiver),
            notifier,
            _runtime: runtime,
        }))
    }
}

impl From<&ServiceHandle> for ServiceDrain {
    fn from(handle: &ServiceHandle) -> Self {
        let mut rx = handle.msg_rx.lock().unwrap_or_else(PoisonError::into_inner);
        handle.notifier.pending.store(false, Ordering::Release);
        Self::from((&mut *rx, handle.notifier.disconnected.as_ref()))
    }
}

#[cfg(test)]
impl ServiceHandle {
    pub(crate) fn disconnected() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        drop(cmd_rx);
        let (_msg_tx, msg_rx) = mpsc::unbounded_channel();
        Self {
            cmd_tx,
            msg_rx: Mutex::new(msg_rx),
            notifier: ServiceNotifier::disconnected(),
            _runtime: vmux_ecs::AsyncRuntime::new(),
        }
    }
}

struct DaemonLockProbe<'a>(&'a ServicePaths);

struct DaemonLockLive(bool);

impl From<DaemonLockProbe<'_>> for DaemonLockLive {
    fn from(probe: DaemonLockProbe<'_>) -> Self {
        match Option::<File>::try_from(ServiceFs(&probe.0.daemon_lock)) {
            Ok(None) => {
                tracing::warn!("socket exists but daemon lock is absent — cleaning up");
                let _ = ServiceRuntimeFiles::from(probe.0);
                Self(false)
            }
            Ok(Some(lock)) => {
                if bool::try_from(ServiceLockFile(&lock)).unwrap_or(false) {
                    tracing::warn!("socket exists but daemon lock is unheld — cleaning up");
                    let _ = ServiceRuntimeFiles::from(probe.0);
                    Self(false)
                } else {
                    Self(true)
                }
            }
            Err(_) => Self(true),
        }
    }
}

impl From<(&mut mpsc::UnboundedReceiver<ServiceMessage>, &AtomicBool)> for ServiceDrain {
    fn from(
        (rx, disconnected): (&mut mpsc::UnboundedReceiver<ServiceMessage>, &AtomicBool),
    ) -> Self {
        let mut messages = Vec::with_capacity(MAX_MESSAGES_PER_DRAIN);
        for _ in 0..MAX_MESSAGES_PER_DRAIN {
            let Ok(message) = rx.try_recv() else {
                return Self {
                    messages,
                    disconnected: disconnected.swap(false, Ordering::AcqRel),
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
}

#[cfg(test)]
mod tests {
    use vmux_test::JobWake;

    use super::*;

    #[test]
    fn forwarding_burst_wakes_consumer_once_until_drain() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (wake, wakes) = JobWake::channel(16);
        let notifier = ServiceNotifier::from(Some(wake.0));

        assert!(
            NotifierForwarded::from((
                &notifier,
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            ))
            .0
        );
        assert!(
            NotifierForwarded::from((
                &notifier,
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            ))
            .0
        );

        assert!(matches!(
            rx.try_recv(),
            Ok(ServiceMessage::ProcessList { processes }) if processes.is_empty()
        ));
        assert!(matches!(
            rx.try_recv(),
            Ok(ServiceMessage::ProcessList { processes }) if processes.is_empty()
        ));
        assert_eq!(wakes.try_iter().count(), 1);

        assert!(!notifier.drained());
        assert!(
            NotifierForwarded::from((
                &notifier,
                &tx,
                ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            ))
            .0
        );

        assert_eq!(wakes.try_iter().count(), 1);
    }

    #[test]
    fn service_message_drain_leaves_excess_messages_for_later_frames() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        for _ in 0..=MAX_MESSAGES_PER_DRAIN {
            tx.send(ServiceMessage::ProcessList {
                processes: Vec::new(),
            })
            .expect("service message should queue");
        }

        let disconnected = AtomicBool::new(false);
        let drained = ServiceDrain::from((&mut rx, &disconnected));

        assert_eq!(drained.messages.len(), MAX_MESSAGES_PER_DRAIN);
        assert!(
            drained.capped,
            "hitting the cap must report capped so the caller re-wakes"
        );
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn service_message_drain_reports_not_capped_when_drained_dry() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        for _ in 0..3 {
            tx.send(ServiceMessage::ProcessList {
                processes: Vec::new(),
            })
            .expect("service message should queue");
        }

        let disconnected = AtomicBool::new(false);
        let drained = ServiceDrain::from((&mut rx, &disconnected));

        assert_eq!(drained.messages.len(), 3);
        assert!(!drained.disconnected);
        assert!(!drained.capped);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn service_message_drain_reports_disconnect() {
        let (_tx, mut rx) = mpsc::unbounded_channel();

        let disconnected = AtomicBool::new(true);
        let drained = ServiceDrain::from((&mut rx, &disconnected));

        assert!(drained.messages.is_empty());
        assert!(drained.disconnected);
        assert!(!drained.capped);
    }

    #[test]
    fn capped_drain_delivers_all_buffered_messages_before_reporting_disconnect() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let notifier = ServiceNotifier::from(None);
        let total = MAX_MESSAGES_PER_DRAIN + 10;
        for _ in 0..total {
            assert!(
                NotifierForwarded::from((
                    &notifier,
                    &tx,
                    ServiceMessage::ProcessList {
                        processes: Vec::new(),
                    },
                ))
                .0
            );
        }
        drop(tx);
        let _ = NotifierDisconnected::from(&notifier);

        let first = ServiceDrain::from((&mut rx, notifier.disconnected.as_ref()));
        assert_eq!(first.messages.len(), MAX_MESSAGES_PER_DRAIN);
        assert!(first.capped);
        assert!(!first.disconnected);

        let second = ServiceDrain::from((&mut rx, notifier.disconnected.as_ref()));
        assert_eq!(second.messages.len(), 10);
        assert!(!second.capped);
        assert!(second.disconnected);
    }
}
