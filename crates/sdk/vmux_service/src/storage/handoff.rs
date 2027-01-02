use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use vmux_api::protocol::ClientMessage;
use vmux_profile::{
    ActiveLeaseBuild, DataLease, DesktopLease, Paths, Product, RuntimeActivated, RuntimeData,
};
use vmux_transport::service::{
    ServiceClientBlockingWrite, ServiceCodec, ServiceMessageBlockingRead,
};

use super::service::{ServiceFs, ServiceLockFile};
use crate::platform::{ConnectedLocalStream, LocalReadTimeout, LocalWriteTimeout, SocketProbe};

pub struct RuntimeHandoff(pub DataLease);

impl TryFrom<()> for RuntimeHandoff {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let mut lease = DataLease::try_from(DesktopLease)?;
        match RuntimeActivated::try_from(&mut lease) {
            Ok(RuntimeActivated) => return Ok(Self(lease)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
        let build = String::try_from(ActiveLeaseBuild(&lease))?;
        let data = Paths::from(()).data;
        let directory = RuntimeData::from((data.as_path(), build.as_str()))
            .0
            .join("services");
        let deadline = Instant::now() + Duration::from_secs(5);
        let _ = BuildServicesShutdown::try_from((directory.as_path(), build.as_str(), deadline))?;
        loop {
            match RuntimeActivated::try_from(&mut lease) {
                Ok(RuntimeActivated) => return Ok(Self(lease)),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err(io::Error::new(
                            io::ErrorKind::TimedOut,
                            format!(
                                "The previous {} service did not release its data",
                                Product::NAME
                            ),
                        ));
                    }
                }
                Err(error) => return Err(error),
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
}

pub(crate) struct RuntimeShutdown;

impl TryFrom<(&Path, &Path, Duration)> for RuntimeShutdown {
    type Error = io::Error;

    fn try_from((socket, lock, timeout): (&Path, &Path, Duration)) -> io::Result<Self> {
        let deadline = Instant::now() + timeout;
        let Some(lock) = Option::<File>::try_from(ServiceFs(lock))? else {
            let _ = SocketShutdownSent::try_from(SocketShutdown { socket, deadline })?;
            return Ok(Self);
        };
        if !lock.metadata()?.is_file() {
            return Err(io::Error::other("invalid service lock"));
        }
        let _ = SocketShutdownSent::try_from(SocketShutdown { socket, deadline })?;
        loop {
            if bool::try_from(ServiceLockFile(&lock))? {
                return Ok(Self);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{} service did not finish shutdown", Product::NAME),
                ));
            }
            thread::sleep(Duration::from_millis(25));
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
        for path in Vec::<PathBuf>::try_from(ServiceFs(directory))? {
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
                format!("{} service shutdown timed out", Product::NAME),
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
                format!("{} service handoff timed out", Product::NAME),
            ));
        }
        let _ =
            LocalWriteTimeout::try_from((&stream, Some(remaining.min(Duration::from_secs(1)))))?;
        if let Err(error) = ServiceClientBlockingWrite::try_from((
            ServiceCodec::default(),
            &mut stream,
            &ClientMessage::Shutdown,
        )) {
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
            let mut reader = io::BufReader::new(&mut stream);
            let _ = ServiceMessageBlockingRead::try_from((ServiceCodec::default(), &mut reader));
        }
        Ok(Self)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;

    use rkyv::rancor;
    use vmux_api::protocol::ServiceMessage;
    use vmux_test::TempDir;
    use vmux_transport::framing::{LengthPrefixedBlockingRead, LengthPrefixedBlockingWrite};

    use super::*;

    #[test]
    fn application_shutdown_does_not_contact_a_socket_reached_through_a_symlink() {
        let directory = TempDir::new("vmux-svc-handoff-sym").unwrap();
        let target = directory.path().join("unrelated.sock");
        let listener = UnixListener::bind(&target).unwrap();
        listener.set_nonblocking(true).unwrap();
        let socket = directory.path().join("copied.sock");
        symlink(&target, &socket).unwrap();
        let lock = directory.path().join("copied.lock");
        File::create(&lock).unwrap();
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
        let listener = UnixListener::bind(&socket).unwrap();
        let file = File::create(&lock).unwrap();
        file.lock().unwrap();
        let (acknowledged, received) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let payload = LengthPrefixedBlockingRead::try_from((
                ServiceCodec::default().framing,
                &mut stream,
            ))
            .unwrap()
            .0
            .unwrap();
            let message = rkyv::from_bytes::<ClientMessage, rancor::Error>(&payload).unwrap();
            assert!(matches!(message, ClientMessage::Shutdown));
            let response = rkyv::to_bytes::<rancor::Error>(&ServiceMessage::ProcessList {
                processes: Vec::new(),
            })
            .unwrap();
            let _ = LengthPrefixedBlockingWrite::try_from((
                ServiceCodec::default().framing,
                &mut stream,
                response.as_slice(),
            ))
            .unwrap();
            acknowledged.send(()).unwrap();
            released.recv_timeout(Duration::from_secs(2)).unwrap();
            drop(file);
        });
        let (done, finished) = mpsc::channel();
        let shutdown = thread::spawn(move || {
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
            Err(mpsc::TryRecvError::Empty)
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
        fs::write(&data, "preserved").unwrap();
        let lock = directory.path().join("service.lock");
        symlink(&data, &lock).unwrap();
        assert!(
            RuntimeShutdown::try_from((
                directory.path().join("absent.sock").as_path(),
                lock.as_path(),
                Duration::from_millis(50)
            ))
            .is_err()
        );
        assert_eq!(fs::read_to_string(data).unwrap(), "preserved");
    }

    #[test]
    fn switching_builds_sends_shutdown_only_to_the_previous_runtime() {
        let directory = TempDir::new("vmux-svc-handoff-switch").unwrap();
        let old = directory.path().join("vmux-local.sock");
        let unrelated = directory.path().join("vmux-dev.sock");
        let listener = UnixListener::bind(&old).unwrap();
        let other = UnixListener::bind(&unrelated).unwrap();
        other.set_nonblocking(true).unwrap();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let payload = LengthPrefixedBlockingRead::try_from((
                ServiceCodec::default().framing,
                &mut stream,
            ))
            .unwrap()
            .0
            .unwrap();
            let message = rkyv::from_bytes::<ClientMessage, rancor::Error>(&payload).unwrap();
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
