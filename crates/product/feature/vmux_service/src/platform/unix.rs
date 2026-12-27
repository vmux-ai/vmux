use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use socket2::{Domain, SockAddr, Socket, Type};
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use vmux_job::process::Descriptors;
use vmux_path::FileLock;
use vmux_profile::ServicePaths;

use super::{
    ConnectedLocalStream, DetachedServiceChild, EffectiveUid, EnteredRawStdin, LocalReadTimeout,
    LocalWriteTimeout, LockedAuthorizationFile, NonblockingLockFlags, RawStdinRead,
    ServiceLogsExecuted, SocketProbe, StdinIsTty,
};

pub(crate) struct AuthFileLock(File);

impl AuthFileLock {
    pub(super) fn new(path: &Path) -> io::Result<Self> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("auth");
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock_file = FileLock::open_regular(&lock_path)?;
        FileLock::lock_exclusive(&lock_file)?;
        Ok(Self(lock_file))
    }
}

impl Drop for AuthFileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Clone, Copy)]
struct RawStdin(RawFd);

impl AsRawFd for RawStdin {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

pub(crate) struct RawStdinGuard {
    async_fd: Option<AsyncFd<RawStdin>>,
    original: libc::termios,
    fd_flags: libc::c_int,
}

impl RawStdinGuard {
    pub(super) fn new() -> Result<Self, String> {
        let mut original = unsafe { mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(format!(
                "cannot read terminal mode: {}",
                io::Error::last_os_error()
            ));
        }
        let fd_flags = unsafe { libc::fcntl(libc::STDIN_FILENO, libc::F_GETFL) };
        if fd_flags < 0 {
            return Err(format!(
                "cannot read stdin flags: {}",
                io::Error::last_os_error()
            ));
        }
        let mut raw = original;
        raw.c_iflag &= !(libc::ICRNL | libc::IXON);
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        (raw.c_cc[libc::VMIN], raw.c_cc[libc::VTIME]) = (1, 0);
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(format!(
                "cannot enter raw mode: {}",
                io::Error::last_os_error()
            ));
        }
        if unsafe {
            libc::fcntl(
                libc::STDIN_FILENO,
                libc::F_SETFL,
                fd_flags | libc::O_NONBLOCK,
            )
        } != 0
        {
            let err = io::Error::last_os_error();
            unsafe {
                let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &original);
            }
            return Err(format!("cannot set nonblocking stdin: {err}"));
        }
        let async_fd = AsyncFd::with_interest(RawStdin(libc::STDIN_FILENO), Interest::READABLE)
            .map_err(|err| {
                unsafe {
                    let _ = libc::fcntl(libc::STDIN_FILENO, libc::F_SETFL, fd_flags);
                    let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &original);
                }
                format!("cannot watch stdin: {err}")
            })?;
        Ok(Self {
            async_fd: Some(async_fd),
            original,
            fd_flags,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct UnixRawStdin<'a>(pub(super) &'a RawStdinGuard);

impl UnixRawStdin<'_> {
    pub(super) async fn read(self) -> Option<Vec<u8>> {
        let async_fd = self.0.async_fd.as_ref()?;
        loop {
            let mut readable = async_fd.readable().await.ok()?;
            let mut buf = [0u8; 256];
            let n = unsafe { libc::read(libc::STDIN_FILENO, buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                return Some(buf[..n as usize].to_vec());
            }
            if n == 0 || io::Error::last_os_error().kind() != io::ErrorKind::WouldBlock {
                return None;
            }
            readable.clear_ready();
        }
    }
}

impl Drop for RawStdinGuard {
    fn drop(&mut self) {
        self.async_fd.take();
        unsafe {
            let _ = libc::fcntl(libc::STDIN_FILENO, libc::F_SETFL, self.fd_flags);
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct UnixPath<'a>(pub(super) &'a Path);

impl UnixPath<'_> {
    pub(super) fn is_socket(self) -> io::Result<Option<bool>> {
        match fs::symlink_metadata(self.0) {
            Ok(metadata) => Ok(Some(metadata.file_type().is_socket())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn connect_local(self) -> io::Result<UnixStream> {
        UnixStream::connect(self.0)
    }

    pub(super) fn connect_local_timeout(self, timeout: Duration) -> io::Result<UnixStream> {
        let connection = Socket::new(Domain::UNIX, Type::STREAM, None)?;
        let address = SockAddr::unix(self.0)?;
        connection.connect_timeout(&address, timeout)?;
        Ok(connection.into())
    }

    pub(super) fn spawn_detached(self) -> io::Result<Child> {
        let log_dir = ServicePaths::log_dir();
        let _ = fs::create_dir_all(&log_dir);
        let stderr = match File::create(ServicePaths::current().log()) {
            Ok(file) => Stdio::from(file),
            Err(error) => {
                tracing::warn!(%error, "could not create service log; stderr will be discarded");
                Stdio::null()
            }
        };
        let mut command = Command::new(self.0);
        Descriptors::isolate(&mut command)?;
        let child = unsafe {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(stderr)
                .pre_exec(|| {
                    if libc::setsid() < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                })
                .spawn()?
        };
        Ok(child)
    }

    pub(super) fn exec_service_logs(self, follow: bool) -> io::Result<i32> {
        let mut command = Command::new("tail");
        if follow {
            command.arg("-f");
        }
        command.arg(self.0);
        Err(command.exec())
    }
}

impl TryFrom<&Path> for SocketProbe {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        UnixPath(path).is_socket().map(Self)
    }
}

impl From<&mut OpenOptions> for NonblockingLockFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl TryFrom<&Path> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        UnixPath(path).connect_local().map(Self)
    }
}

impl TryFrom<(&Path, Duration)> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from((path, timeout): (&Path, Duration)) -> io::Result<Self> {
        UnixPath(path).connect_local_timeout(timeout).map(Self)
    }
}

impl TryFrom<(&UnixStream, Option<Duration>)> for LocalReadTimeout {
    type Error = io::Error;

    fn try_from((stream, timeout): (&UnixStream, Option<Duration>)) -> io::Result<Self> {
        stream.set_read_timeout(timeout)?;
        Ok(Self(()))
    }
}

impl TryFrom<(&UnixStream, Option<Duration>)> for LocalWriteTimeout {
    type Error = io::Error;

    fn try_from((stream, timeout): (&UnixStream, Option<Duration>)) -> io::Result<Self> {
        stream.set_write_timeout(timeout)?;
        Ok(Self(()))
    }
}

impl TryFrom<&Path> for LockedAuthorizationFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        AuthFileLock::new(path).map(Self)
    }
}

impl TryFrom<&Path> for DetachedServiceChild {
    type Error = io::Error;

    fn try_from(binary: &Path) -> io::Result<Self> {
        UnixPath(binary).spawn_detached().map(Self)
    }
}

impl From<()> for EffectiveUid {
    fn from((): ()) -> Self {
        Self(unsafe { libc::geteuid() })
    }
}

impl From<()> for StdinIsTty {
    fn from((): ()) -> Self {
        Self(unsafe {
            libc::isatty(libc::STDIN_FILENO) != 0 && libc::isatty(libc::STDOUT_FILENO) != 0
        })
    }
}

impl TryFrom<()> for EnteredRawStdin {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        RawStdinGuard::new().map(Self)
    }
}

impl<'a> From<&'a RawStdinGuard> for RawStdinRead<'a> {
    fn from(guard: &'a RawStdinGuard) -> Self {
        Self(Box::pin(UnixRawStdin(guard).read()))
    }
}

impl TryFrom<(&Path, bool)> for ServiceLogsExecuted {
    type Error = io::Error;

    fn try_from((log_path, follow): (&Path, bool)) -> io::Result<Self> {
        UnixPath(log_path).exec_service_logs(follow).map(Self)
    }
}
