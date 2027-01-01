use std::env;
use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use bevy_tasks::IoTaskPool;
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use vmux_ecs::time::Clock;

use crate::host::{HidPrimitive, HidRequest};

const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub(crate) const HID_BASE_READ_TIMEOUT: Duration = Duration::from_secs(2);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Serialize)]
struct HidBrokerRequest {
    primitives: Vec<HidPrimitive>,
}

#[derive(Deserialize)]
struct HidBrokerHandshake {
    ready: bool,
}

#[derive(Deserialize)]
struct HidBrokerResponse {
    error: Option<String>,
}

pub(super) struct SimulatorEnvConfig {
    pub(super) developer_dir: Option<OsString>,
    #[cfg(target_os = "macos")]
    pub(super) developer_dir_utf8: Option<String>,
}

pub(super) struct ProcessSimulatorEnv;

impl From<ProcessSimulatorEnv> for SimulatorEnvConfig {
    fn from(_: ProcessSimulatorEnv) -> Self {
        let developer_dir = env::var_os("DEVELOPER_DIR");
        #[cfg(target_os = "macos")]
        let developer_dir_utf8 = developer_dir
            .as_ref()
            .and_then(|value| value.to_str())
            .filter(|value| !value.trim().is_empty())
            .map(ToOwned::to_owned);
        Self {
            developer_dir,
            #[cfg(target_os = "macos")]
            developer_dir_utf8,
        }
    }
}

pub(crate) struct HidBrokerStarted(pub(crate) UnboundedSender<HidRequest>);

impl TryFrom<(&Handle, PathBuf, String)> for HidBrokerStarted {
    type Error = io::Error;

    fn try_from((runtime, axe, udid): (&Handle, PathBuf, String)) -> io::Result<Self> {
        let client = HidBrokerClient::try_from((axe, udid))?;
        let (sender, mut receiver) = unbounded_channel::<HidRequest>();
        runtime.spawn_blocking(move || {
            if let Err(error) =
                HidBrokerResponse::try_from((&client, Vec::new(), HID_BASE_READ_TIMEOUT))
            {
                tracing::warn!("could not warm simulator input: {error}");
            }
            let mut pending = None;
            loop {
                let mut request = match pending.take() {
                    Some(request) => request,
                    None => match receiver.blocking_recv() {
                        Some(request) => request,
                        None => return,
                    },
                };
                if request.coalescible {
                    while let Ok(next) = receiver.try_recv() {
                        if next.coalescible {
                            request = next;
                        } else {
                            pending = Some(next);
                            break;
                        }
                    }
                }
                let read_timeout = HID_BASE_READ_TIMEOUT.saturating_add(Duration::from(&request));
                if let Err(error) =
                    HidBrokerResponse::try_from((&client, request.primitives, read_timeout))
                {
                    tracing::warn!("fast simulator input failed: {error}");
                    let _ = FallbackRun::from((
                        client.axe.as_path(),
                        client.udid.as_str(),
                        request.fallback,
                    ));
                }
            }
        });
        Ok(Self(sender))
    }
}

struct SpawnedBroker(());

impl From<(&Path, &str)> for SpawnedBroker {
    fn from((axe, udid): (&Path, &str)) -> Self {
        let mut command = Command::new(axe);
        command
            .args(["hid-broker", "--udid", udid])
            .env("AXE_HID_STABILIZATION_MS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        IoTaskPool::get()
            .spawn(async move {
                match command.status() {
                    Ok(s) if s.success() => {}
                    other => tracing::error!("simulator command failed ({other:?}): {command:?}"),
                }
            })
            .detach();
        Self(())
    }
}

struct FallbackRun(());

impl From<(&Path, &str, Vec<String>)> for FallbackRun {
    fn from((axe, udid, arguments): (&Path, &str, Vec<String>)) -> Self {
        let mut command = Command::new(axe);
        command.args(arguments).args(["--udid", udid]);
        match command.status() {
            Ok(s) if s.success() => {}
            other => tracing::warn!("simulator input fallback failed: {other:?}"),
        }
        Self(())
    }
}

struct HidMessageBytes(Vec<u8>);

impl TryFrom<&mut UnixStream> for HidMessageBytes {
    type Error = io::Error;

    fn try_from(stream: &mut UnixStream) -> io::Result<Self> {
        let mut data = Vec::new();
        let mut byte = [0u8; 1];
        while data.len() <= MAX_MESSAGE_BYTES {
            let count = match stream.read(&mut byte) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if count == 0 {
                break;
            }
            if byte[0] == b'\n' {
                return Ok(Self(data));
            }
            data.push(byte[0]);
        }
        let _ = stream.shutdown(Shutdown::Both);
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "AXe HID broker message is missing or too large",
        ))
    }
}

struct SuffixedEndpoint(PathBuf);

impl From<(&Path, &str)> for SuffixedEndpoint {
    fn from((endpoint, suffix): (&Path, &str)) -> Self {
        let mut path = endpoint.as_os_str().to_os_string();
        path.push(suffix);
        Self(path.into())
    }
}

struct PrivateLock(File);

impl TryFrom<&Path> for PrivateLock {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let lock = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_CLOEXEC | libc::O_NOFOLLOW)
            .open(path)?;
        let metadata = lock.metadata()?;
        let uid = unsafe { libc::getuid() };
        if !metadata.file_type().is_file() || metadata.uid() != uid || metadata.mode() & 0o077 != 0
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "AXe HID lock is not a private owned file",
            ));
        }
        Ok(Self(lock))
    }
}

struct LockAcquired(bool);

impl TryFrom<&File> for LockAcquired {
    type Error = io::Error;

    fn try_from(lock: &File) -> io::Result<Self> {
        loop {
            let result = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if result == 0 {
                return Ok(Self(true));
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(Self(false));
            }
            return Err(error);
        }
    }
}

struct StartupLock(File);

impl TryFrom<(&Path, Instant)> for StartupLock {
    type Error = io::Error;

    fn try_from((endpoint, deadline): (&Path, Instant)) -> io::Result<Self> {
        let lock =
            PrivateLock::try_from(SuffixedEndpoint::from((endpoint, ".lock")).0.as_path())?.0;
        loop {
            if LockAcquired::try_from(&lock)?.0 {
                return Ok(Self(lock));
            }
            if Instant::from(&Clock::default()) >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "AXe HID broker startup lock timed out",
                ));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

struct BrokerAlive(bool);

impl TryFrom<&Path> for BrokerAlive {
    type Error = io::Error;

    fn try_from(endpoint: &Path) -> io::Result<Self> {
        let lock = PrivateLock::try_from(
            SuffixedEndpoint::from((endpoint, ".lifetime.lock"))
                .0
                .as_path(),
        )?
        .0;
        Ok(Self(!LockAcquired::try_from(&lock)?.0))
    }
}

struct StaleEndpointRemoved(());

impl TryFrom<&Path> for StaleEndpointRemoved {
    type Error = io::Error;

    fn try_from(endpoint: &Path) -> io::Result<Self> {
        let metadata = match fs::symlink_metadata(endpoint) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self(())),
            Err(error) => return Err(error),
        };
        let uid = unsafe { libc::getuid() };
        if !metadata.file_type().is_socket() || metadata.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to remove an unowned AXe HID endpoint",
            ));
        }
        fs::remove_file(endpoint)?;
        Ok(Self(()))
    }
}

struct PrivateDirectory(());

impl TryFrom<(&Path, u32)> for PrivateDirectory {
    type Error = io::Error;

    fn try_from((path, uid): (&Path, u32)) -> io::Result<Self> {
        match DirBuilder::new().mode(0o700).create(path) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.file_type().is_dir() || metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "AXe HID directory is not private and owned",
            ));
        }
        Ok(Self(()))
    }
}

struct DeveloperDirectory(PathBuf);

impl TryFrom<()> for DeveloperDirectory {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        if let Some(path) = SimulatorEnvConfig::from(ProcessSimulatorEnv).developer_dir {
            return fs::canonicalize(path).map(Self);
        }
        let output = Command::new("xcode-select").arg("-p").output()?;
        if !output.status.success() {
            return Err(io::Error::other("xcode-select could not resolve Xcode"));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        fs::canonicalize(path).map(Self)
    }
}

struct Fnv1a64(u64);

impl From<&str> for Fnv1a64 {
    fn from(value: &str) -> Self {
        let mut hash = 14_695_981_039_346_656_037u64;
        for byte in value.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
        }
        Self(hash)
    }
}

struct HidEndpointPath(PathBuf);

impl From<(&str, &Path, &Path, u32)> for HidEndpointPath {
    fn from((udid, developer, temporary, uid): (&str, &Path, &Path, u32)) -> Self {
        let directory = temporary.join(format!("axe-hid-{uid}"));
        let simulator = Fnv1a64::from(udid).0;
        let developer = Fnv1a64::from(developer.to_string_lossy().as_ref()).0;
        Self(directory.join(format!("{simulator:x}-{developer:x}-v2.sock")))
    }
}

struct ConnectedHidStream(UnixStream);

impl TryFrom<&Path> for ConnectedHidStream {
    type Error = io::Error;

    fn try_from(endpoint: &Path) -> io::Result<Self> {
        let mut stream = UnixStream::connect(endpoint)?;
        stream.set_read_timeout(Some(HID_BASE_READ_TIMEOUT))?;
        stream.set_write_timeout(Some(HID_BASE_READ_TIMEOUT))?;
        let handshake: HidBrokerHandshake =
            serde_json::from_slice(&HidMessageBytes::try_from(&mut stream)?.0)?;
        if !handshake.ready {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "AXe HID broker session is stale",
            ));
        }
        Ok(Self(stream))
    }
}

struct HidBrokerClient {
    axe: PathBuf,
    udid: String,
    endpoint: PathBuf,
}

impl TryFrom<(PathBuf, String)> for HidBrokerClient {
    type Error = io::Error;

    fn try_from((axe, udid): (PathBuf, String)) -> io::Result<Self> {
        let developer = DeveloperDirectory::try_from(())?.0;
        let temporary = env::temp_dir();
        let uid = unsafe { libc::getuid() };
        let endpoint =
            HidEndpointPath::from((udid.as_str(), developer.as_path(), temporary.as_path(), uid)).0;
        let _ = PrivateDirectory::try_from((
            endpoint
                .parent()
                .ok_or_else(|| io::Error::other("AXe HID endpoint has no directory"))?,
            uid,
        ))?;
        Ok(Self {
            axe,
            udid,
            endpoint,
        })
    }
}

impl TryFrom<(&HidBrokerClient, Vec<HidPrimitive>, Duration)> for HidBrokerResponse {
    type Error = io::Error;

    fn try_from(
        (client, primitives, read_timeout): (&HidBrokerClient, Vec<HidPrimitive>, Duration),
    ) -> io::Result<Self> {
        let mut stream = UnixStream::try_from(client)?;
        stream.set_read_timeout(Some(read_timeout))?;
        let mut data = serde_json::to_vec(&HidBrokerRequest { primitives })?;
        data.push(b'\n');
        stream.write_all(&data)?;
        let response: Self = serde_json::from_slice(&HidMessageBytes::try_from(&mut stream)?.0)?;
        if let Some(error) = response.error {
            return Err(io::Error::other(error));
        }
        Ok(response)
    }
}

impl TryFrom<&HidBrokerClient> for UnixStream {
    type Error = io::Error;

    fn try_from(client: &HidBrokerClient) -> io::Result<Self> {
        if let Ok(ConnectedHidStream(stream)) =
            ConnectedHidStream::try_from(client.endpoint.as_path())
        {
            return Ok(stream);
        }
        let deadline = Instant::from(&Clock::default()) + STARTUP_TIMEOUT;
        let _startup_lock = StartupLock::try_from((client.endpoint.as_path(), deadline))?.0;
        if let Ok(ConnectedHidStream(stream)) =
            ConnectedHidStream::try_from(client.endpoint.as_path())
        {
            return Ok(stream);
        }
        let mut spawned = false;
        while Instant::from(&Clock::default()) < deadline {
            if !spawned && !BrokerAlive::try_from(client.endpoint.as_path())?.0 {
                let _ = StaleEndpointRemoved::try_from(client.endpoint.as_path())?;
                let _ = SpawnedBroker::from((client.axe.as_path(), client.udid.as_str()));
                spawned = true;
            }
            thread::sleep(Duration::from_millis(50));
            if let Ok(ConnectedHidStream(stream)) =
                ConnectedHidStream::try_from(client.endpoint.as_path())
            {
                return Ok(stream);
            }
        }
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "AXe HID broker did not become ready",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_matches_the_axe_protocol() {
        let endpoint = HidEndpointPath::from((
            "174D774A-1F21-455C-AB54-AF19D513988A",
            Path::new("/Applications/Xcode.app/Contents/Developer"),
            Path::new("/private/var/folders/example/T"),
            501,
        ))
        .0;

        assert_eq!(
            endpoint.file_name().and_then(|name| name.to_str()),
            Some("8924da6ea82aea1b-8987718aa6246ff8-v2.sock")
        );
    }
}
