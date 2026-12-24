use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use vmux_ecs::time::Clock;

use crate::host::{HidPrimitive, HidRequest};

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
        let developer_dir = std::env::var_os("DEVELOPER_DIR");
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

pub(crate) trait HidBrokerPlatform {
    const MAX_MESSAGE_BYTES: usize = 64 * 1024;
    const BASE_READ_TIMEOUT: Duration = Duration::from_secs(2);
    const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

    fn start_hid_broker(
        runtime: &tokio::runtime::Handle,
        axe: PathBuf,
        udid: String,
    ) -> io::Result<UnboundedSender<HidRequest>> {
        let client = HidBrokerClient::new(axe, udid)?;
        let (sender, receiver) = unbounded_channel();
        runtime.spawn_blocking(move || client.run(receiver));
        Ok(sender)
    }

    fn spawn_broker(axe: &Path, udid: &str) {
        let mut command = Command::new(axe);
        command
            .args(["hid-broker", "--udid", udid])
            .env("AXE_HID_STABILIZATION_MS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        bevy_tasks::IoTaskPool::get()
            .spawn(async move {
                match command.status() {
                    Ok(s) if s.success() => {}
                    other => tracing::error!("simulator command failed ({other:?}): {command:?}"),
                }
            })
            .detach();
    }

    fn run_fallback(axe: &Path, udid: &str, arguments: Vec<String>) {
        let mut command = Command::new(axe);
        command.args(arguments).args(["--udid", udid]);
        match command.status() {
            Ok(s) if s.success() => {}
            other => tracing::warn!("simulator input fallback failed: {other:?}"),
        }
    }

    fn read_hid_message(stream: &mut UnixStream) -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        let mut byte = [0u8; 1];
        while data.len() <= Self::MAX_MESSAGE_BYTES {
            let count = match stream.read(&mut byte) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if count == 0 {
                break;
            }
            if byte[0] == b'\n' {
                return Ok(data);
            }
            data.push(byte[0]);
        }
        let _ = stream.shutdown(Shutdown::Both);
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "AXe HID broker message is missing or too large",
        ))
    }

    fn acquire_startup_lock(endpoint: &Path, deadline: Instant) -> io::Result<File> {
        let lock = Self::open_private_lock(&Self::suffixed_endpoint(endpoint, ".lock"))?;
        loop {
            if Self::try_lock(&lock)? {
                return Ok(lock);
            }
            if Clock::real().now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "AXe HID broker startup lock timed out",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn broker_is_alive(endpoint: &Path) -> io::Result<bool> {
        let lock = Self::open_private_lock(&Self::suffixed_endpoint(endpoint, ".lifetime.lock"))?;
        Ok(!Self::try_lock(&lock)?)
    }

    fn remove_stale_endpoint(endpoint: &Path) -> io::Result<()> {
        let metadata = match fs::symlink_metadata(endpoint) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        let uid = unsafe { libc::getuid() };
        if !metadata.file_type().is_socket() || metadata.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to remove an unowned AXe HID endpoint",
            ));
        }
        fs::remove_file(endpoint)
    }

    fn suffixed_endpoint(endpoint: &Path, suffix: &str) -> PathBuf {
        let mut path = endpoint.as_os_str().to_os_string();
        path.push(suffix);
        path.into()
    }

    fn open_private_lock(path: &Path) -> io::Result<File> {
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
        Ok(lock)
    }

    fn try_lock(lock: &File) -> io::Result<bool> {
        loop {
            let result = unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if result == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(error);
        }
    }

    fn ensure_private_directory(path: &Path, uid: u32) -> io::Result<()> {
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
        Ok(())
    }

    fn developer_directory() -> io::Result<PathBuf> {
        if let Some(path) = SimulatorEnvConfig::from(ProcessSimulatorEnv).developer_dir {
            return fs::canonicalize(path);
        }
        let output = Command::new("xcode-select").arg("-p").output()?;
        if !output.status.success() {
            return Err(io::Error::other("xcode-select could not resolve Xcode"));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        fs::canonicalize(path)
    }

    fn hid_endpoint_path(udid: &str, developer: &Path, temporary: &Path, uid: u32) -> PathBuf {
        let directory = temporary.join(format!("axe-hid-{uid}"));
        let simulator = Self::fnv1a64(udid);
        let developer = Self::fnv1a64(&developer.to_string_lossy());
        directory.join(format!("{simulator:x}-{developer:x}-v2.sock"))
    }

    fn fnv1a64(value: &str) -> u64 {
        let mut hash = 14_695_981_039_346_656_037u64;
        for byte in value.bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211);
        }
        hash
    }

    fn connect_hid_stream(endpoint: &Path) -> io::Result<UnixStream> {
        let mut stream = UnixStream::connect(endpoint)?;
        stream.set_read_timeout(Some(Self::BASE_READ_TIMEOUT))?;
        stream.set_write_timeout(Some(Self::BASE_READ_TIMEOUT))?;
        let handshake: HidBrokerHandshake =
            serde_json::from_slice(&Self::read_hid_message(&mut stream)?)?;
        if !handshake.ready {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "AXe HID broker session is stale",
            ));
        }
        Ok(stream)
    }
}

struct HidBrokerClient {
    axe: PathBuf,
    udid: String,
    endpoint: PathBuf,
}

impl HidBrokerClient {
    fn new(axe: PathBuf, udid: String) -> io::Result<Self> {
        let developer = super::Host::developer_directory()?;
        let temporary = std::env::temp_dir();
        let uid = unsafe { libc::getuid() };
        let endpoint = super::Host::hid_endpoint_path(&udid, &developer, &temporary, uid);
        super::Host::ensure_private_directory(
            endpoint
                .parent()
                .ok_or_else(|| io::Error::other("AXe HID endpoint has no directory"))?,
            uid,
        )?;
        Ok(Self {
            axe,
            udid,
            endpoint,
        })
    }

    fn run(self, mut receiver: UnboundedReceiver<HidRequest>) {
        if let Err(error) = self.exchange(Vec::new(), super::Host::BASE_READ_TIMEOUT) {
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
            let read_timeout = request.read_timeout(super::Host::BASE_READ_TIMEOUT);
            if let Err(error) = self.exchange(request.primitives, read_timeout) {
                tracing::warn!("fast simulator input failed: {error}");
                super::Host::run_fallback(&self.axe, &self.udid, request.fallback);
            }
        }
    }

    fn exchange(&self, primitives: Vec<HidPrimitive>, read_timeout: Duration) -> io::Result<()> {
        let mut stream = self.ready_stream()?;
        stream.set_read_timeout(Some(read_timeout))?;
        let mut data = serde_json::to_vec(&HidBrokerRequest { primitives })?;
        data.push(b'\n');
        stream.write_all(&data)?;
        let response: HidBrokerResponse =
            serde_json::from_slice(&super::Host::read_hid_message(&mut stream)?)?;
        if let Some(error) = response.error {
            return Err(io::Error::other(error));
        }
        Ok(())
    }

    fn ready_stream(&self) -> io::Result<UnixStream> {
        if let Ok(stream) = super::Host::connect_hid_stream(&self.endpoint) {
            return Ok(stream);
        }
        let deadline = Clock::real().now() + super::Host::STARTUP_TIMEOUT;
        let _startup_lock = super::Host::acquire_startup_lock(&self.endpoint, deadline)?;
        if let Ok(stream) = super::Host::connect_hid_stream(&self.endpoint) {
            return Ok(stream);
        }
        let mut spawned = false;
        while Clock::real().now() < deadline {
            if !spawned && !super::Host::broker_is_alive(&self.endpoint)? {
                super::Host::remove_stale_endpoint(&self.endpoint)?;
                super::Host::spawn_broker(&self.axe, &self.udid);
                spawned = true;
            }
            std::thread::sleep(Duration::from_millis(50));
            if let Ok(stream) = super::Host::connect_hid_stream(&self.endpoint) {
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
    use super::super::Host;
    use super::*;

    #[test]
    fn endpoint_matches_the_axe_protocol() {
        let endpoint = Host::hid_endpoint_path(
            "174D774A-1F21-455C-AB54-AF19D513988A",
            Path::new("/Applications/Xcode.app/Contents/Developer"),
            Path::new("/private/var/folders/example/T"),
            501,
        );

        assert_eq!(
            endpoint.file_name().and_then(|name| name.to_str()),
            Some("8924da6ea82aea1b-8987718aa6246ff8-v2.sock")
        );
    }
}
