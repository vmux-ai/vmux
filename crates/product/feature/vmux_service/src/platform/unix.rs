use std::fs::{self, File, OpenOptions};
use std::future::Future;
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
use vmux_profile::ServicePaths;

pub(crate) struct UnixHost;

pub(crate) struct AuthFileLock(File);

impl Drop for AuthFileLock {
    fn drop(&mut self) {
        unsafe {
            libc::flock(self.0.as_raw_fd(), libc::LOCK_UN);
        }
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

impl Drop for RawStdinGuard {
    fn drop(&mut self) {
        self.async_fd.take();
        unsafe {
            let _ = libc::fcntl(libc::STDIN_FILENO, libc::F_SETFL, self.fd_flags);
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
    }
}

pub(crate) trait UnixServicePlatform {
    fn is_socket(path: &Path) -> io::Result<Option<bool>>;

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions);

    fn connect_local(path: &Path) -> io::Result<UnixStream>;

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<UnixStream>;

    fn set_local_read_timeout(stream: &UnixStream, timeout: Option<Duration>) -> io::Result<()>;

    fn set_local_write_timeout(stream: &UnixStream, timeout: Option<Duration>) -> io::Result<()>;

    fn lock_authorization_file(path: &Path) -> io::Result<AuthFileLock>;

    fn spawn_detached(binary: &Path) -> io::Result<Child>;

    fn effective_uid() -> u32;

    fn process_is_alive(pid: i32) -> bool;

    fn send_signal(pid: i32, signal: i32) -> io::Result<()>;

    fn terminate_process(pid: i32) -> io::Result<()>;

    fn kill_process(pid: i32) -> io::Result<()>;

    fn stdin_is_tty() -> bool;

    fn enter_raw_stdin() -> Result<RawStdinGuard, String>;

    fn read_raw_stdin(guard: &RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send;

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32>;
}

impl UnixServicePlatform for UnixHost {
    fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        match fs::symlink_metadata(path) {
            Ok(metadata) => Ok(Some(metadata.file_type().is_socket())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn connect_local(path: &Path) -> io::Result<UnixStream> {
        UnixStream::connect(path)
    }

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<UnixStream> {
        let connection = Socket::new(Domain::UNIX, Type::STREAM, None)?;
        let address = SockAddr::unix(path)?;
        connection.connect_timeout(&address, timeout)?;
        Ok(connection.into())
    }

    fn set_local_read_timeout(stream: &UnixStream, timeout: Option<Duration>) -> io::Result<()> {
        stream.set_read_timeout(timeout)
    }

    fn set_local_write_timeout(stream: &UnixStream, timeout: Option<Duration>) -> io::Result<()> {
        stream.set_write_timeout(timeout)
    }

    fn lock_authorization_file(path: &Path) -> io::Result<AuthFileLock> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let name = path.file_name().and_then(|v| v.to_str()).unwrap_or("auth");
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&lock_path)?;
        if !lock_file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "authorization lock path must be a regular file",
            ));
        }
        loop {
            if unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(AuthFileLock(lock_file))
    }

    fn spawn_detached(binary: &Path) -> io::Result<Child> {
        let log_dir = ServicePaths::log_dir();
        let _ = fs::create_dir_all(&log_dir);
        let stderr = match File::create(ServicePaths::current().log()) {
            Ok(file) => Stdio::from(file),
            Err(error) => {
                tracing::warn!(%error, "could not create service log; stderr will be discarded");
                Stdio::null()
            }
        };
        let mut command = Command::new(binary);
        vmux_job::process::Descriptors::isolate(&mut command)?;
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

    fn effective_uid() -> u32 {
        unsafe { libc::geteuid() }
    }

    fn process_is_alive(pid: i32) -> bool {
        if pid <= 1 {
            return false;
        }
        unsafe { libc::kill(pid, 0) == 0 }
    }

    fn send_signal(pid: i32, signal: i32) -> io::Result<()> {
        if pid <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        let result = unsafe { libc::kill(pid, signal) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            Ok(())
        } else {
            Err(error)
        }
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        Self::send_signal(pid, libc::SIGTERM)
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        Self::send_signal(pid, libc::SIGKILL)
    }

    fn stdin_is_tty() -> bool {
        unsafe { libc::isatty(libc::STDIN_FILENO) != 0 && libc::isatty(libc::STDOUT_FILENO) != 0 }
    }

    fn enter_raw_stdin() -> Result<RawStdinGuard, String> {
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
        Ok(RawStdinGuard {
            async_fd: Some(async_fd),
            original,
            fd_flags,
        })
    }

    async fn read_raw_stdin(guard: &RawStdinGuard) -> Option<Vec<u8>> {
        let async_fd = guard.async_fd.as_ref()?;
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

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        let mut command = Command::new("tail");
        if follow {
            command.arg("-f");
        }
        command.arg(log_path);
        Err(command.exec())
    }
}
