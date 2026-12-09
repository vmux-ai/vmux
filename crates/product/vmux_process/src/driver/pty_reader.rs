#[cfg(unix)]
use std::io;
use std::io::Read;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;
use vmux_ecs::TokioRuntime;

pub(crate) struct PtyReader;

impl PtyReader {
    pub(crate) fn join(handle: Option<JoinHandle<()>>) {
        let Some(handle) = handle else {
            return;
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !handle.is_finished() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn blocking_handle() -> tokio::runtime::Handle {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            return handle;
        }
        static FALLBACK: OnceLock<TokioRuntime> = OnceLock::new();
        vmux_ecs::TokioRuntimeOps(FALLBACK.get_or_init(TokioRuntime::new))
            .handle()
            .clone()
    }

    pub(crate) fn schedule_wake(
        delay: Duration,
        tx: mpsc::UnboundedSender<()>,
        pending: Arc<AtomicBool>,
    ) {
        Self::blocking_handle().spawn(async move {
            tokio::time::sleep(delay).await;
            pending.store(false, Ordering::Release);
            let _ = tx.send(());
        });
    }

    #[cfg(unix)]
    pub(crate) fn spawn_unix(
        _id: ProcessId,
        reader: Box<dyn Read + Send>,
        reader_fd: RawFd,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Arc<AtomicBool>, OwnedFd, JoinHandle<()>), String> {
        let dup_fd = unsafe { libc::fcntl(reader_fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(format!(
                "failed to duplicate PTY reader fd: {}",
                io::Error::last_os_error()
            ));
        }
        let poll_fd = unsafe { OwnedFd::from_raw_fd(dup_fd) };
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(format!(
                "failed to create PTY reader stop pipe: {}",
                io::Error::last_os_error()
            ));
        }
        let stop_rx = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let stop_tx = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        for fd in [stop_rx.as_raw_fd(), stop_tx.as_raw_fd()] {
            if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                return Err(format!(
                    "failed to configure PTY reader stop pipe: {}",
                    io::Error::last_os_error()
                ));
            }
        }
        let in_flight = Arc::new(AtomicBool::new(false));
        let thread_in_flight = Arc::clone(&in_flight);
        let handle = Self::blocking_handle().spawn_blocking(move || {
            Self::run_unix(
                reader,
                poll_fd,
                stop_rx,
                pty_tx,
                wake_tx,
                thread_in_flight,
                send_delay,
            );
        });
        Ok((in_flight, stop_tx, handle))
    }

    #[cfg(unix)]
    fn run_unix(
        mut reader: Box<dyn Read + Send>,
        poll_fd: OwnedFd,
        stop_rx: OwnedFd,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        in_flight: Arc<AtomicBool>,
        send_delay: Duration,
    ) {
        let mut buf = [0u8; 4096];
        let reader_fd = poll_fd.as_raw_fd();
        let stop_fd = stop_rx.as_raw_fd();
        loop {
            let mut poll_fds = [
                libc::pollfd {
                    fd: reader_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stop_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), 2, -1) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if poll_fds[1].revents != 0
                || (poll_fds[0].revents & (libc::POLLNVAL | libc::POLLERR)) != 0
            {
                break;
            }
            in_flight.store(true, Ordering::Release);
            match reader.read(&mut buf) {
                Ok(0) => {
                    in_flight.store(false, Ordering::Release);
                    break;
                }
                Ok(n) => {
                    if !send_delay.is_zero() {
                        std::thread::sleep(send_delay);
                    }
                    let sent = pty_tx.send(buf[..n].to_vec()).is_ok();
                    in_flight.store(false, Ordering::Release);
                    if !sent {
                        break;
                    }
                    let _ = wake_tx.send(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    in_flight.store(false, Ordering::Release);
                }
                Err(_) => {
                    in_flight.store(false, Ordering::Release);
                    break;
                }
            }
        }
        drop(stop_rx);
        let _ = wake_tx.send(());
    }

    #[cfg(not(unix))]
    pub(crate) fn spawn_fallback(
        _id: ProcessId,
        mut reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<JoinHandle<()>, String> {
        Ok(Self::blocking_handle().spawn_blocking(move || {
            let mut buf = [0u8; 4096];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if !send_delay.is_zero() {
                            std::thread::sleep(send_delay);
                        }
                        if pty_tx.send(buf[..n].to_vec()).is_err() {
                            break;
                        }
                        let _ = wake_tx.send(());
                    }
                    Err(_) => break,
                }
            }
            let _ = wake_tx.send(());
        }))
    }
}
