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

pub(crate) struct RunningDaemon(i32);

impl RunningDaemon {
    const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
    const SIGTERM_GRACE: Duration = Duration::from_millis(500);

    pub(crate) fn new(pid: i32) -> Self {
        Self(pid)
    }

    fn wait_for_exit(&self, deadline: Instant) -> bool {
        while Instant::now() < deadline {
            if !self.is_alive() {
                return true;
            }
            thread::sleep(Duration::from_millis(25));
        }
        !self.is_alive()
    }

    pub(super) fn is_alive(&self) -> bool {
        ProcessAlive::from(self.0).0
    }

    fn terminate(&self) -> io::Result<()> {
        ProcessTerminated::try_from(self.0).map(|_| ())
    }

    fn kill(&self) -> io::Result<()> {
        ProcessKilled::try_from(self.0).map(|_| ())
    }

    pub(crate) fn replace<F>(&self, send_shutdown: F) -> ReplaceOutcome
    where
        F: FnOnce() -> io::Result<()>,
    {
        if !self.is_alive() {
            return ReplaceOutcome::AlreadyDead;
        }

        if send_shutdown().is_ok() && self.wait_for_exit(Instant::now() + Self::SHUTDOWN_GRACE) {
            tracing::info!(pid = self.0, "old daemon exited via Shutdown handshake");
            return ReplaceOutcome::GracefulShutdown;
        }

        tracing::warn!(pid = self.0, "Shutdown timed out, escalating to SIGTERM");
        let _ = self.terminate();
        if self.wait_for_exit(Instant::now() + Self::SIGTERM_GRACE) {
            return ReplaceOutcome::SigtermExit;
        }

        tracing::warn!(pid = self.0, "SIGTERM timed out, escalating to SIGKILL");
        let _ = self.kill();
        let _ = self.wait_for_exit(Instant::now() + Duration::from_millis(500));
        ReplaceOutcome::SigkillExit
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn already_dead_pid_returns_alreadydead() {
        let mut pid = 999_999;
        while RunningDaemon::new(pid).is_alive() {
            pid -= 1;
        }
        let outcome = RunningDaemon::new(pid).replace(|| Ok(()));
        assert_eq!(outcome, ReplaceOutcome::AlreadyDead);
    }

    #[test]
    fn rejects_non_process_pids() {
        for pid in [-1, 0, 1] {
            assert!(!RunningDaemon::new(pid).is_alive());
            assert!(RunningDaemon::new(pid).terminate().is_err());
            assert_eq!(
                RunningDaemon::new(pid).replace(|| Ok(())),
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

        let outcome = RunningDaemon::new(pid).replace(|| {
            let _ = ProcessTerminated::try_from(pid);
            Ok(())
        });
        assert_eq!(outcome, ReplaceOutcome::GracefulShutdown);
    }

    #[test]
    fn escalates_to_sigterm_when_shutdown_send_fails() {
        let pid = RunningDaemon::spawn_test_sleep();

        let outcome = RunningDaemon::new(pid).replace(|| {
            Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "no socket",
            ))
        });
        assert_eq!(outcome, ReplaceOutcome::SigtermExit);
    }
}
