use std::fmt;
use std::io;

use crate::platform::{PidLivenessProbe, SentProcessSignal};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SignalKind {
    Interrupt,
    Terminate,
    Kill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessLiveness {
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

impl std::error::Error for ProcessSignalError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PermissionDenied { source, .. } | Self::Failed { source, .. } => Some(source),
            Self::InvalidPid(_) | Self::Unsupported { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProcessSignal(u32);

impl ProcessSignal {
    pub const fn new(pid: u32) -> Self {
        Self(pid)
    }

    pub const fn pid(self) -> u32 {
        self.0
    }

    pub fn liveness(pid: u32) -> ProcessLiveness {
        PidLivenessProbe::from(pid).0
    }

    pub fn is_alive(pid: u32) -> bool {
        Self::liveness(pid) == ProcessLiveness::Alive
    }

    pub fn interrupt(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, false, SignalKind::Interrupt)).map(|sent| sent.0)
    }

    pub fn terminate(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, false, SignalKind::Terminate)).map(|sent| sent.0)
    }

    pub fn kill(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, false, SignalKind::Kill)).map(|sent| sent.0)
    }

    pub fn interrupt_group(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, true, SignalKind::Interrupt)).map(|sent| sent.0)
    }

    pub fn terminate_group(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, true, SignalKind::Terminate)).map(|sent| sent.0)
    }

    pub fn kill_group(pid: u32) -> Result<SignalDelivery, ProcessSignalError> {
        SentProcessSignal::try_from((pid, true, SignalKind::Kill)).map(|sent| sent.0)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::process::CommandExt;

    use super::*;

    #[test]
    fn rejects_invalid_pids_for_liveness_and_signals() {
        for invalid in [0, 1] {
            assert_eq!(
                ProcessSignal::liveness(invalid),
                ProcessLiveness::InvalidPid
            );
            assert!(!ProcessSignal::is_alive(invalid));
            assert!(matches!(
                ProcessSignal::terminate(invalid),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                ProcessSignal::kill(invalid),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                ProcessSignal::terminate_group(invalid),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
            assert!(matches!(
                ProcessSignal::kill_group(invalid),
                Err(ProcessSignalError::InvalidPid(pid)) if pid == invalid
            ));
        }
    }

    #[cfg(unix)]
    #[test]
    fn probes_current_process_and_terminates_spawned_child() {
        let current = std::process::id();
        assert_eq!(ProcessSignal::liveness(current), ProcessLiveness::Alive);
        assert!(ProcessSignal::is_alive(current));

        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(ProcessSignal::is_alive(pid));
        assert_eq!(
            ProcessSignal::terminate(pid).unwrap(),
            SignalDelivery::Delivered
        );
        let _ = child.wait().unwrap();

        assert_eq!(ProcessSignal::liveness(pid), ProcessLiveness::NotFound);
        assert!(!ProcessSignal::is_alive(pid));
        assert_eq!(
            ProcessSignal::terminate(pid).unwrap(),
            SignalDelivery::AlreadyExited
        );
        assert_eq!(
            ProcessSignal::kill(pid).unwrap(),
            SignalDelivery::AlreadyExited
        );
    }

    #[cfg(unix)]
    #[test]
    fn kills_spawned_process_group() {
        let mut child = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 30"])
            .process_group(0)
            .spawn()
            .unwrap();
        let pid = child.id();
        assert!(ProcessSignal::is_alive(pid));
        assert_eq!(
            ProcessSignal::kill_group(pid).unwrap(),
            SignalDelivery::Delivered
        );
        let _ = child.wait().unwrap();
        assert!(!ProcessSignal::is_alive(pid));
        assert_eq!(
            ProcessSignal::kill_group(pid).unwrap(),
            SignalDelivery::AlreadyExited
        );
    }
}
