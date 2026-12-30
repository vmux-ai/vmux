use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use vmux_job::process::{Descriptors, ProcessGroup};

use crate::Settings;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod other;

pub(crate) struct MachineCommand(pub(crate) Command);

#[derive(Clone, Copy)]
pub(crate) struct NativeBackendSupport;

#[derive(Clone, Copy)]
pub(crate) struct NativeVmRun;

pub(crate) struct UnixHttpRequest<'a> {
    pub(crate) socket: &'a Path,
    pub(crate) timeout: Duration,
    pub(crate) method: &'a str,
    pub(crate) path: &'a str,
    pub(crate) body: &'a [u8],
}

pub(crate) struct UnixHttpResponse(pub(crate) Vec<u8>);

impl TryFrom<UnixHttpRequest<'_>> for UnixHttpResponse {
    type Error = io::Error;

    fn try_from(request: UnixHttpRequest<'_>) -> io::Result<Self> {
        let mut stream = UnixStream::connect(request.socket)?;
        stream.set_read_timeout(Some(request.timeout))?;
        stream.set_write_timeout(Some(request.timeout))?;
        write!(
            stream,
            "{} {} HTTP/1.0\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            request.method,
            request.path,
            request.body.len()
        )?;
        stream.write_all(request.body)?;
        let mut bytes = Vec::new();
        stream.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP response is too large",
            ));
        }
        Ok(Self(bytes))
    }
}

pub(crate) struct ControlListener(pub(crate) UnixListener);

impl TryFrom<&Path> for ControlListener {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let listener = UnixListener::bind(path)?;
        listener.set_nonblocking(true)?;
        Ok(Self(listener))
    }
}

pub(crate) struct StopFrameStream(pub(crate) UnixStream);

impl TryFrom<UnixStream> for StopFrameStream {
    type Error = io::Error;

    fn try_from(mut stream: UnixStream) -> io::Result<Self> {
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
        Ok(Self(stream))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct StopCommandSent(pub(crate) ());

impl TryFrom<(&Path, &str)> for StopCommandSent {
    type Error = io::Error;

    fn try_from((path, refused_message): (&Path, &str)) -> io::Result<Self> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"STOP\n")?;
        let mut reply = [0; 9];
        stream.read_exact(&mut reply)?;
        if &reply != b"STOPPING\n" {
            return Err(io::Error::other(refused_message));
        }
        Ok(Self(()))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileDevIno(pub(crate) (u64, u64));

impl TryFrom<&File> for FileDevIno {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        let metadata = file.metadata()?;
        Ok(Self((metadata.dev(), metadata.ino())))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileRemovedIfExists(pub(crate) ());

impl TryFrom<&Path> for FileRemovedIfExists {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        match fs::remove_file(path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self(())),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct CancellableProcessExit(pub(crate) ExitStatus);

impl<F: Fn() -> io::Result<()>> TryFrom<(&mut Command, F)> for CancellableProcessExit {
    type Error = io::Error;

    fn try_from((command, check): (&mut Command, F)) -> io::Result<Self> {
        check()?;
        command.process_group(0);
        Descriptors::try_from(&mut *command)?;
        let mut child = command.spawn()?;
        let group = ProcessGroup::try_from(child.id())?;
        let result = loop {
            if let Err(error) = check() {
                break Err(error);
            }
            match child.try_wait() {
                Ok(Some(status)) => break Ok(status),
                Ok(None) => thread::sleep(Duration::from_millis(25)),
                Err(error) => break Err(error),
            }
        };
        if result.is_err() {
            let _ = <()>::try_from(&group);
            let _ = child.kill();
            let _ = child.wait();
        }
        result.map(Self)
    }
}

pub(crate) struct EngineHelperSpec<'a, F> {
    pub(crate) helper: &'a Path,
    pub(crate) settings: &'a Settings,
    pub(crate) owner_scope: Option<&'a Path>,
    pub(crate) log: File,
    pub(crate) check: F,
}

pub(crate) struct EngineHelperProcess(pub(crate) Child);

impl<F: Fn() -> io::Result<()>> TryFrom<EngineHelperSpec<'_, F>> for EngineHelperProcess {
    type Error = io::Error;

    fn try_from(spec: EngineHelperSpec<'_, F>) -> io::Result<Self> {
        let mut command = Command::new(spec.helper);
        command
            .arg("run")
            .arg(spec.settings.directory.join("settings.ron"))
            .stdin(Stdio::null())
            .stdout(spec.log.try_clone()?)
            .stderr(spec.log);
        command.process_group(0);
        command.env_remove("VMUX_ENGINE_OWNER");
        if let Some(scope) = spec.owner_scope {
            command.env("VMUX_ENGINE_OWNER", scope);
        }
        Descriptors::try_from(&mut command)?;
        (spec.check)()?;
        command.spawn().map(Self)
    }
}
