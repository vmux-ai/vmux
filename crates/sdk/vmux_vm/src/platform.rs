use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

#[cfg(target_os = "macos")]
pub(crate) use macos::Platform;
#[cfg(not(target_os = "macos"))]
pub(crate) use other::Platform;
pub(crate) use ssh::SshConfig;

use crate::Settings;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;
mod ssh;

pub(crate) trait VmPlatform {
    fn machine_command(
        helper: &Path,
        settings: &Settings,
        configuration: &Path,
    ) -> io::Result<Command>;

    fn set_owner_only_permissions(path: &Path) -> io::Result<()>;

    fn require_native_backend() -> io::Result<()>;

    fn run_native(settings: Settings) -> io::Result<()>;

    fn unix_http_exchange(
        socket: &Path,
        timeout: Duration,
        method: &str,
        path: &str,
        body: &[u8],
    ) -> io::Result<Vec<u8>> {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        write!(
            stream,
            "{method} {path} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )?;
        stream.write_all(body)?;
        let mut bytes = Vec::new();
        stream.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP response is too large",
            ));
        }
        Ok(bytes)
    }

    fn bind_control_listener(path: &Path) -> io::Result<UnixListener> {
        let listener = UnixListener::bind(path)?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    }

    fn read_stop_frame(mut stream: UnixStream) -> io::Result<UnixStream> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut bytes = [0; 5];
        stream.read_exact(&mut bytes)?;
        if &bytes != b"STOP\n" {
            let _ = stream.write_all(b"INVALID\n");
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid VM control request",
            ));
        }
        Ok(stream)
    }

    fn send_stop_command(path: &Path, refused_message: &str) -> io::Result<()> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"STOP\n")?;
        let mut reply = [0; 9];
        stream.read_exact(&mut reply)?;
        if &reply != b"STOPPING\n" {
            return Err(io::Error::other(refused_message));
        }
        Ok(())
    }

    fn file_dev_ino(file: &File) -> io::Result<(u64, u64)> {
        let metadata = file.metadata()?;
        Ok((metadata.dev(), metadata.ino()))
    }

    fn remove_file_if_exists(path: &Path) -> io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    fn run_cancellable(
        command: &mut Command,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<ExitStatus> {
        check()?;
        command.process_group(0);
        vmux_job::process::Descriptors::isolate(command)?;
        let mut child = command.spawn()?;
        let group = vmux_job::process::ProcessGroup::of(child.id())?;
        let result = loop {
            if let Err(error) = check() {
                break Err(error);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(error) => break Err(error),
            }
        };
        if result.is_err() {
            let _ = group.kill();
            let _ = child.kill();
            let _ = child.wait();
        }
        result
    }

    fn spawn_engine_helper(
        helper: &Path,
        settings: &Settings,
        owner_scope: Option<&Path>,
        log: File,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Child> {
        let mut command = Command::new(helper);
        command
            .arg("run")
            .arg(settings.directory.join("settings.ron"))
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        command.process_group(0);
        command.env_remove("VMUX_ENGINE_OWNER");
        if let Some(scope) = owner_scope {
            command.env("VMUX_ENGINE_OWNER", scope);
        }
        vmux_job::process::Descriptors::isolate(&mut command)?;
        check()?;
        command.spawn()
    }
}
