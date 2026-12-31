use std::io;
use std::thread;
use std::time::{Duration, Instant};

use crate::platform::{ProcessAlive, ProcessKilled, ProcessTerminated};

#[derive(Debug, PartialEq, Eq)]
pub enum ReplaceOutcome {
    GracefulShutdown,
    SigtermExit,
    SigkillExit,
    AlreadyDead,
}

pub(crate) struct RunningDaemon(pub(crate) i32);

impl RunningDaemon {
    const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
    const SIGTERM_GRACE: Duration = Duration::from_millis(500);
}

impl From<&RunningDaemon> for bool {
    fn from(daemon: &RunningDaemon) -> Self {
        ProcessAlive::from(daemon.0).0
    }
}

impl<F: FnOnce() -> io::Result<()>> From<(&RunningDaemon, F)> for ReplaceOutcome {
    fn from((daemon, send_shutdown): (&RunningDaemon, F)) -> Self {
        if !bool::from(daemon) {
            return Self::AlreadyDead;
        }
        let wait_for_exit = |deadline: Instant| {
            while Instant::now() < deadline {
                if !bool::from(daemon) {
                    return true;
                }
                thread::sleep(Duration::from_millis(25));
            }
            !bool::from(daemon)
        };

        if send_shutdown().is_ok() && wait_for_exit(Instant::now() + RunningDaemon::SHUTDOWN_GRACE)
        {
            tracing::info!(pid = daemon.0, "old daemon exited via Shutdown handshake");
            return Self::GracefulShutdown;
        }

        tracing::warn!(pid = daemon.0, "Shutdown timed out, escalating to SIGTERM");
        let _ = ProcessTerminated::try_from(daemon.0);
        if wait_for_exit(Instant::now() + RunningDaemon::SIGTERM_GRACE) {
            return Self::SigtermExit;
        }

        tracing::warn!(pid = daemon.0, "SIGTERM timed out, escalating to SIGKILL");
        let _ = ProcessKilled::try_from(daemon.0);
        let _ = wait_for_exit(Instant::now() + Duration::from_millis(500));
        Self::SigkillExit
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn already_dead_pid_returns_alreadydead() {
        let mut pid = 999_999;
        while bool::from(&RunningDaemon(pid)) {
            pid -= 1;
        }
        let outcome = ReplaceOutcome::from((&RunningDaemon(pid), || Ok(())));
        assert_eq!(outcome, ReplaceOutcome::AlreadyDead);
    }

    #[test]
    fn rejects_non_process_pids() {
        for pid in [-1, 0, 1] {
            assert!(!bool::from(&RunningDaemon(pid)));
            assert!(ProcessTerminated::try_from(pid).is_err());
            assert_eq!(
                ReplaceOutcome::from((&RunningDaemon(pid), || Ok(()))),
                ReplaceOutcome::AlreadyDead
            );
        }
    }

    impl RunningDaemon {
        fn spawn_test_sleep() -> i32 {
            let child = Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("spawn sleep");
            let pid = child.id() as i32;
            thread::spawn(move || {
                let mut c = child;
                let _ = c.wait();
            });
            pid
        }
    }

    #[test]
    fn graceful_shutdown_when_send_succeeds_and_pid_exits() {
        let pid = RunningDaemon::spawn_test_sleep();

        let outcome = ReplaceOutcome::from((&RunningDaemon(pid), || {
            let _ = ProcessTerminated::try_from(pid);
            Ok(())
        }));
        assert_eq!(outcome, ReplaceOutcome::GracefulShutdown);
    }

    #[test]
    fn escalates_to_sigterm_when_shutdown_send_fails() {
        let pid = RunningDaemon::spawn_test_sleep();

        let outcome = ReplaceOutcome::from((&RunningDaemon(pid), || {
            Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "no socket",
            ))
        }));
        assert_eq!(outcome, ReplaceOutcome::SigtermExit);
    }
}
