#[cfg(unix)]
use std::io;
use std::io::Read;
#[cfg(unix)]
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
#[cfg(unix)]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::sync::mpsc;
use vmux_api::protocol::ProcessId;

pub(crate) struct PtyReader;

impl PtyReader {
    #[cfg(unix)]
    pub(crate) fn spawn_unix(
        id: ProcessId,
        reader: Box<dyn Read + Send>,
        reader_fd: RawFd,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Arc<AtomicBool>, OwnedFd, JoinHandle<()>), String> {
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
        let handle = std::thread::Builder::new()
            .name(format!("pty-reader-{}", &id.to_string()[..8]))
            .spawn(move || {
                Self::run_unix(
                    reader,
                    reader_fd,
                    stop_rx,
                    pty_tx,
                    wake_tx,
                    thread_in_flight,
                    send_delay,
                );
            })
            .map_err(|error| format!("failed to spawn PTY reader: {error}"))?;
        Ok((in_flight, stop_tx, handle))
    }

    #[cfg(unix)]
    fn run_unix(
        mut reader: Box<dyn Read + Send>,
        reader_fd: RawFd,
        stop_rx: OwnedFd,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        in_flight: Arc<AtomicBool>,
        send_delay: Duration,
    ) {
        let mut buf = [0u8; 4096];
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
            if poll_fds[1].revents != 0 {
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
        id: ProcessId,
        mut reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<JoinHandle<()>, String> {
        std::thread::Builder::new()
            .name(format!("pty-reader-{}", &id.to_string()[..8]))
            .spawn(move || {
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
            })
            .map_err(|error| format!("failed to spawn PTY reader: {error}"))
    }
}
