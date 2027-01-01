use std::error::Error;
use std::fmt;
use std::io;

use crate::platform::{PidLivenessProbe, SentProcessSignal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalKind {
    Terminate,
    Kill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Liveness {
    Alive,
    NotFound,
    InvalidPid,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalDelivery {
    Delivered,
    AlreadyExited,
}

#[derive(Debug)]
pub enum ProcessSignalError {
    InvalidPid(u32),
    PermissionDenied { pid: u32, source: io::Error },
    Unsupported { pid: u32 },
    Failed { pid: u32, source: io::Error },
}

impl fmt::Display for ProcessSignalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPid(pid) => write!(formatter, "invalid process id: {pid}"),
            Self::PermissionDenied { pid, source } => {
                write!(
                    formatter,
                    "permission denied signaling process {pid}: {source}"
                )
            }
            Self::Unsupported { pid } => {
                write!(
                    formatter,
                    "signaling process {pid} is unsupported on this platform"
                )
            }
            Self::Failed { pid, source } => {
                write!(formatter, "failed to signal process {pid}: {source}")
            }
        }
    }
}

impl Error for ProcessSignalError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::PermissionDenied { source, .. } | Self::Failed { source, .. } => Some(source),
            Self::InvalidPid(_) | Self::Unsupported { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Signal(u32);

impl From<u32> for Signal {
    fn from(pid: u32) -> Self {
        Self(pid)
    }
}

impl From<Signal> for u32 {
    fn from(signal: Signal) -> Self {
        signal.0
    }
}

impl From<Signal> for Liveness {
    fn from(signal: Signal) -> Self {
        PidLivenessProbe::from(signal.0).0
    }
}

impl TryFrom<(Signal, SignalKind)> for SignalDelivery {
    type Error = ProcessSignalError;

    fn try_from((signal, kind): (Signal, SignalKind)) -> Result<Self, Self::Error> {
        SentProcessSignal::try_from((signal.0, false, kind)).map(|sent| sent.0)
    }
}

impl From<Signal> for bool {
    fn from(signal: Signal) -> Self {
        Liveness::from(signal) == Liveness::Alive
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;
    #[cfg(unix)]
    use std::process::{self, Command};

    use super::*;

    #[test]
    fn rejects_invalid_pids_for_liveness_and_signals() {
        for invalid in [0, 1] {
            assert_eq!(Liveness::from(Signal::from(invalid)), Liveness::InvalidPid);
            assert!(!bool::from(Signal::from(invalid)));
            assert!(matches!(
                SignalDelivery::try_from((Signal::from(invalid), SignalKind::Terminate)),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                SignalDelivery::try_from((Signal::from(invalid), SignalKind::Kill)),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                SentProcessSignal::try_from((invalid, true, SignalKind::Terminate)),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                SentProcessSignal::try_from((invalid, true, SignalKind::Kill)),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn probes_current_process_and_terminates_spawned_child() {
        let current = process::id();
        assert_eq!(Liveness::from(Signal::from(current)), Liveness::Alive);
        assert!(bool::from(Signal::from(current)));

        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(bool::from(Signal::from(pid)));
        assert_eq!(
            SignalDelivery::try_from((Signal::from(pid), SignalKind::Terminate)).unwrap(),
            SignalDelivery::Delivered
        );
        let _ = child.wait().unwrap();

        assert_eq!(Liveness::from(Signal::from(pid)), Liveness::NotFound);
        assert!(!bool::from(Signal::from(pid)));
        assert_eq!(
            SignalDelivery::try_from((Signal::from(pid), SignalKind::Terminate)).unwrap(),
            SignalDelivery::AlreadyExited
        );
        assert_eq!(
            SignalDelivery::try_from((Signal::from(pid), SignalKind::Kill)).unwrap(),
            SignalDelivery::AlreadyExited
        );
    }

    #[cfg(unix)]
    #[test]
    fn kills_spawned_process_group() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(bool::from(Signal::from(pid)));
        assert_eq!(
            SentProcessSignal::try_from((pid, true, SignalKind::Kill))
                .unwrap()
                .0,
            SignalDelivery::Delivered
        );
        let _ = child.wait().unwrap();
        assert!(!bool::from(Signal::from(pid)));
        assert_eq!(
            SentProcessSignal::try_from((pid, true, SignalKind::Kill))
                .unwrap()
                .0,
            SignalDelivery::AlreadyExited
        );
    }
}
