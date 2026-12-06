use std::time::{Duration, Instant};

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
            std::thread::sleep(Duration::from_millis(25));
        }
        !self.is_alive()
    }

    pub(super) fn is_alive(&self) -> bool {
        if self.0 <= 1 {
            return false;
        }
        unsafe { libc::kill(self.0, 0) == 0 }
    }

    fn signal(&self, signal: i32) -> std::io::Result<()> {
        if self.0 <= 1 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        let result = unsafe { libc::kill(self.0, signal) };
        if result == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(())
        } else {
            Err(error)
        }
    }

    pub(crate) fn replace<F>(&self, send_shutdown: F) -> ReplaceOutcome
    where
        F: FnOnce() -> std::io::Result<()>,
    {
        if !self.is_alive() {
            return ReplaceOutcome::AlreadyDead;
        }

        if send_shutdown().is_ok() && self.wait_for_exit(Instant::now() + Self::SHUTDOWN_GRACE) {
            tracing::info!(pid = self.0, "old daemon exited via Shutdown handshake");
            return ReplaceOutcome::GracefulShutdown;
        }

        tracing::warn!(pid = self.0, "Shutdown timed out, escalating to SIGTERM");
        let _ = self.signal(libc::SIGTERM);
        if self.wait_for_exit(Instant::now() + Self::SIGTERM_GRACE) {
            return ReplaceOutcome::SigtermExit;
        }

        tracing::warn!(pid = self.0, "SIGTERM timed out, escalating to SIGKILL");
        let _ = self.signal(libc::SIGKILL);
        let _ = self.wait_for_exit(Instant::now() + Duration::from_millis(500));
        ReplaceOutcome::SigkillExit
    }
}

#[cfg(test)]
mod tests {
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
            assert!(RunningDaemon::new(pid).signal(libc::SIGTERM).is_err());
            assert_eq!(
                RunningDaemon::new(pid).replace(|| Ok(())),
                ReplaceOutcome::AlreadyDead
            );
        }
    }

    impl RunningDaemon {
        fn spawn_test_sleep() -> i32 {
            let child = std::process::Command::new("sleep")
                .arg("60")
                .spawn()
                .expect("spawn sleep");
            let pid = child.id() as i32;
            std::thread::spawn(move || {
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
            unsafe { libc::kill(pid, libc::SIGTERM) };
            Ok(())
        });
        assert_eq!(outcome, ReplaceOutcome::GracefulShutdown);
    }

    #[test]
    fn escalates_to_sigterm_when_shutdown_send_fails() {
        let pid = RunningDaemon::spawn_test_sleep();

        let outcome = RunningDaemon::new(pid).replace(|| {
            Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "no socket",
            ))
        });
        assert_eq!(outcome, ReplaceOutcome::SigtermExit);
    }
}
