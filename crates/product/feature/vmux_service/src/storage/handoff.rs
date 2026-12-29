use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use vmux_api::protocol::ClientMessage;
use vmux_profile::{DataLease, Paths};
use vmux_transport::service::ServiceCodec;

use super::service::{ServiceFs, ServiceLockFile};
use crate::platform::{ConnectedLocalStream, LocalReadTimeout, LocalWriteTimeout, SocketProbe};

pub struct RuntimeHandoff {
    deadline: Instant,
}

impl RuntimeHandoff {
    pub fn acquire() -> io::Result<DataLease> {
        let mut lease = DataLease::reserve_desktop()?;
        match lease.activate_runtime() {
            Ok(()) => return Ok(lease),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        let build = lease.active_build()?;
        let data = Paths::current().shared_data();
        let directory = Paths::runtime_data_for(&data, &build).join("services");
        let handoff = Self {
            deadline: Instant::now() + Duration::from_secs(5),
        };
        let _ = BuildServicesShutdown::try_from((
            directory.as_path(),
            build.as_str(),
            handoff.deadline,
        ))?;
        loop {
            match lease.activate_runtime() {
                Ok(()) => return Ok(lease),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= handoff.deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            "The previous Vmux service did not release its data",
                        ));
                    }
                }
                Err(error) => return Err(error),
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

pub(crate) struct RuntimeShutdown;

impl TryFrom<(&Path, &Path, Duration)> for RuntimeShutdown {
    type Error = io::Error;

    fn try_from((socket, lock, timeout): (&Path, &Path, Duration)) -> io::Result<Self> {
        let deadline = Instant::now() + timeout;
        let Some(lock) = ServiceFs(lock).open_nonblocking_lock()? else {
            let _ = SocketShutdownSent::try_from(SocketShutdown { socket, deadline })?;
            return Ok(Self);
        };
        if !ServiceLockFile(&lock).is_file()? {
            return Err(io::Error::other("invalid service lock"));
        }
        let _ = SocketShutdownSent::try_from(SocketShutdown { socket, deadline })?;
        loop {
            if ServiceLockFile(&lock).try_lock_and_unlock()? {
                return Ok(Self);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Vmux service did not finish shutdown",
                ));
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

struct BuildServicesShutdown;

impl TryFrom<(&Path, &str, Instant)> for BuildServicesShutdown {
    type Error = io::Error;

    fn try_from((directory, build, deadline): (&Path, &str, Instant)) -> io::Result<Self> {
        if !directory.exists() {
            return Ok(Self);
        }
        let prefix = format!("vmux-{build}");
        for path in ServiceFs(directory).read_dir_paths()? {
            if path.extension().and_then(|extension| extension.to_str()) != Some("sock") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            if stem != prefix && !stem.starts_with(&format!("{prefix}-")) {
                continue;
            }
            let _ = SocketShutdownSent::try_from(SocketShutdown {
                socket: &path,
                deadline,
            })?;
        }
        Ok(Self)
    }
}

struct SocketShutdown<'a> {
    socket: &'a Path,
    deadline: Instant,
}

struct SocketShutdownSent;

impl TryFrom<SocketShutdown<'_>> for SocketShutdownSent {
    type Error = io::Error;

    fn try_from(shutdown: SocketShutdown<'_>) -> io::Result<Self> {
        match SocketProbe::try_from(shutdown.socket)?.0 {
            Some(true) => {}
            Some(false) => return Err(io::Error::other("invalid service socket")),
            None => return Ok(Self),
        }
        let remaining = shutdown.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Vmux service shutdown timed out",
            ));
        }
        let mut stream = match ConnectedLocalStream::try_from((
            shutdown.socket,
            remaining.min(Duration::from_secs(1)),
        )) {
            Ok(ConnectedLocalStream(stream)) => stream,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(Self);
            }
            Err(error) => return Err(error),
        };
        let remaining = shutdown.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Vmux service handoff timed out",
            ));
        }
        let _ =
            LocalWriteTimeout::try_from((&stream, Some(remaining.min(Duration::from_secs(1)))))?;
        if let Err(error) =
            ServiceCodec::default().write_client_blocking(&mut stream, &ClientMessage::Shutdown)
        {
            if matches!(
                error.kind(),
                io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
            ) {
                return Ok(Self);
            }
            return Err(error);
        }
        let remaining = shutdown.deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            let _ = LocalReadTimeout::try_from((&stream, Some(remaining)))?;
            let _ =
                ServiceCodec::default().read_service_blocking(&mut io::BufReader::new(&mut stream));
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn application_shutdown_does_not_contact_a_socket_reached_through_a_symlink() {
        let directory = TempDir::new("vmux-svc-handoff-sym").unwrap();
        let target = directory.path().join("unrelated.sock");
        let listener = std::os::unix::net::UnixListener::bind(&target).unwrap();
        listener.set_nonblocking(true).unwrap();
        let socket = directory.path().join("copied.sock");
        std::os::unix::fs::symlink(&target, &socket).unwrap();
        let lock = directory.path().join("copied.lock");
        std::fs::File::create(&lock).unwrap();
        assert!(
            RuntimeShutdown::try_from((
                socket.as_path(),
                lock.as_path(),
                Duration::from_millis(50)
            ))
            .is_err()
        );
        assert!(
            matches!(listener.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
        );
    }

    #[test]
    fn application_shutdown_waits_for_the_daemon_lease_after_its_acknowledgement() {
        let directory = TempDir::new("vmux-svc-handoff-lease").unwrap();
        let socket = directory.path().join("service.sock");
        let lock = directory.path().join("service.lock");
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let file = std::fs::File::create(&lock).unwrap();
        file.lock().unwrap();
        let (acknowledged, received) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let payload = ServiceCodec::default()
                .read_raw_blocking(&mut stream)
                .unwrap()
                .unwrap();
            let message = rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap();
            assert!(matches!(message, ClientMessage::Shutdown));
            let response = rkyv::to_bytes::<rkyv::rancor::Error>(
                &vmux_api::protocol::ServiceMessage::ProcessList {
                    processes: Vec::new(),
                },
            )
            .unwrap();
            ServiceCodec::default()
                .write_raw_blocking(&mut stream, &response)
                .unwrap();
            acknowledged.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(file);
        });
        let (done, finished) = std::sync::mpsc::channel();
        let shutdown = std::thread::spawn(move || {
            done.send(
                RuntimeShutdown::try_from((
                    socket.as_path(),
                    lock.as_path(),
                    Duration::from_secs(2),
                ))
                .map(|_| ()),
            )
            .unwrap()
        });
        received.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(matches!(
            finished.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        release.send(()).unwrap();
        finished
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        server.join().unwrap();
        shutdown.join().unwrap();
    }

    #[test]
    fn application_shutdown_does_not_follow_a_daemon_lock_symlink() {
        let directory = TempDir::new("vmux-svc-handoff-lock").unwrap();
        let data = directory.path().join("data");
        std::fs::write(&data, "preserved").unwrap();
        let lock = directory.path().join("service.lock");
        std::os::unix::fs::symlink(&data, &lock).unwrap();
        assert!(
            RuntimeShutdown::try_from((
                directory.path().join("absent.sock").as_path(),
                lock.as_path(),
                Duration::from_millis(50)
            ))
            .is_err()
        );
        assert_eq!(std::fs::read_to_string(data).unwrap(), "preserved");
    }

    #[test]
    fn switching_builds_sends_shutdown_only_to_the_previous_runtime() {
        let directory = TempDir::new("vmux-svc-handoff-switch").unwrap();
        let old = directory.path().join("vmux-local.sock");
        let unrelated = directory.path().join("vmux-dev.sock");
        let listener = std::os::unix::net::UnixListener::bind(&old).unwrap();
        let other = std::os::unix::net::UnixListener::bind(&unrelated).unwrap();
        other.set_nonblocking(true).unwrap();
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let payload = ServiceCodec::default()
                .read_raw_blocking(&mut stream)
                .unwrap()
                .unwrap();
            let message = rkyv::from_bytes::<ClientMessage, rkyv::rancor::Error>(&payload).unwrap();
            assert!(matches!(message, ClientMessage::Shutdown));
        });
        let _ = BuildServicesShutdown::try_from((
            directory.path(),
            "local",
            Instant::now() + Duration::from_secs(1),
        ))
        .unwrap();
        worker.join().unwrap();
        assert!(matches!(other.accept(), Err(error) if error.kind() == io::ErrorKind::WouldBlock));
    }
}
