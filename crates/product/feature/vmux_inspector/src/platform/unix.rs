use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
#[cfg(test)]
use std::os::unix::fs::PermissionsExt;
#[cfg(test)]
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};

use crate::platform::InspectPlatform;

const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SOCKET_LINE_BYTES: u64 = 4 * 1024 * 1024;

pub(crate) struct Host;

impl InspectPlatform for Host {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
    }

    fn discover_live_sockets(dir: &Path) -> Vec<(String, PathBuf)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut live = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("sock") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Some(pid) = stem
                .rsplit_once('-')
                .and_then(|(_, raw)| raw.parse::<i32>().ok())
            else {
                continue;
            };
            let dead = pid <= 1
                || (unsafe { libc::kill(pid, 0) } != 0
                    && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH));
            if dead {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            live.push((stem.to_string(), path));
        }
        live.sort_by(|left, right| left.0.cmp(&right.0));
        live
    }

    fn query_socket(
        path: &Path,
        request: &InspectRemoteRequest,
    ) -> Result<InspectRemoteResponse, String> {
        let mut stream = UnixStream::connect(path).map_err(|error| error.to_string())?;
        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
        let mut encoded = serde_json::to_vec(request).map_err(|error| error.to_string())?;
        encoded.push(b'\n');
        stream
            .write_all(&encoded)
            .map_err(|error| error.to_string())?;
        let _ = stream.shutdown(std::net::Shutdown::Write);
        let mut line = String::new();
        let mut reader = BufReader::new(stream.take(MAX_SOCKET_LINE_BYTES));
        reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        serde_json::from_str::<InspectRemoteResponse>(line.trim())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
pub(crate) fn bind_private_for_test(path: &Path) -> std::io::Result<UnixListener> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    listener.set_nonblocking(true)?;
    Ok(listener)
}
