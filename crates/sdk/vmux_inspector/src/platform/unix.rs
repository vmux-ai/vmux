use std::fs;
#[cfg(test)]
use std::io;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
#[cfg(test)]
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse};
#[cfg(test)]
use vmux_path::{FileModeSet, PrivateDirEnsured, SecurePath};
use vmux_process::Signal;

use super::{LiveInspectSockets, SocketQueryReply};

const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SOCKET_LINE_BYTES: u64 = 4 * 1024 * 1024;

impl From<&Path> for LiveInspectSockets {
    fn from(dir: &Path) -> Self {
        let Ok(entries) = fs::read_dir(dir) else {
            return Self(Vec::new());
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
                .and_then(|(_, raw)| raw.parse::<u32>().ok())
            else {
                continue;
            };
            if !bool::from(Signal::from(pid)) {
                let _ = fs::remove_file(&path);
                continue;
            }
            live.push((stem.to_string(), path));
        }
        live.sort_by(|left, right| left.0.cmp(&right.0));
        Self(live)
    }
}

impl TryFrom<(&Path, &InspectRemoteRequest)> for SocketQueryReply {
    type Error = String;

    fn try_from((path, request): (&Path, &InspectRemoteRequest)) -> Result<Self, String> {
        let mut stream = UnixStream::connect(path).map_err(|error| error.to_string())?;
        let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
        let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));
        let mut encoded = serde_json::to_vec(request).map_err(|error| error.to_string())?;
        encoded.push(b'\n');
        stream
            .write_all(&encoded)
            .map_err(|error| error.to_string())?;
        let _ = stream.shutdown(Shutdown::Write);
        let mut line = String::new();
        let mut reader = BufReader::new(stream.take(MAX_SOCKET_LINE_BYTES));
        reader
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        serde_json::from_str::<InspectRemoteResponse>(line.trim())
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
pub(crate) fn bind_private_for_test(path: &Path) -> io::Result<UnixListener> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        PrivateDirEnsured::try_from(parent).map(|_| ())?;
    }
    let _ = fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    let _ = FileModeSet::try_from((path, SecurePath::PRIVATE_FILE_MODE));
    listener.set_nonblocking(true)?;
    Ok(listener)
}
