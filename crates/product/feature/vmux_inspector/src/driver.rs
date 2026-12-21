use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(all(unix, test))]
use std::os::unix::fs::PermissionsExt;
#[cfg(all(unix, test))]
use std::os::unix::net::UnixListener;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vmux_api::inspect::{InspectRemoteRequest, InspectRemoteResponse, PostMortemSnapshot};
use vmux_inspect::{MAX_POST_MORTEM_BYTES, PostMortemArchive};

const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_SOCKET_LINE_BYTES: u64 = 4 * 1024 * 1024;

pub struct InspectSocketIo;

impl InspectSocketIo {
    #[cfg(all(unix, test))]
    pub fn bind_private(path: &Path) -> std::io::Result<UnixListener> {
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

    #[cfg(unix)]
    pub fn discover_live_sockets(dir: &Path) -> Vec<(String, PathBuf)> {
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

    #[cfg(not(unix))]
    pub fn discover_live_sockets(_dir: &Path) -> Vec<(String, PathBuf)> {
        Vec::new()
    }

    #[cfg(unix)]
    pub fn query_socket(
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

    #[cfg(not(unix))]
    pub fn query_socket(
        _: &Path,
        _: &InspectRemoteRequest,
    ) -> Result<InspectRemoteResponse, String> {
        Err(std::io::Error::other("local inspect sockets require Unix").to_string())
    }

    pub fn load_post_mortem(path: &Path) -> Result<PostMortemSnapshot, String> {
        let metadata = std::fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err("post-mortem snapshot must be a regular file".to_string());
        }
        if metadata.len() > MAX_POST_MORTEM_BYTES as u64 {
            return Err("post-mortem snapshot exceeds size limit".to_string());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = options.open(path).map_err(|error| error.to_string())?;
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.file_type().is_file() {
            return Err("post-mortem snapshot must be a regular file".to_string());
        }
        if opened.len() > MAX_POST_MORTEM_BYTES as u64 {
            return Err("post-mortem snapshot exceeds size limit".to_string());
        }
        let mut bytes = Vec::new();
        file.take((MAX_POST_MORTEM_BYTES + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        Ok(PostMortemArchive::try_from(bytes.as_slice())?.0)
    }

    #[cfg(test)]
    pub fn save_post_mortem(path: &Path, archive: &PostMortemArchive) -> Result<(), String> {
        let bytes = Vec::<u8>::try_from(archive)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(path, bytes).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::inspect::{
        ConnectionStatus, PluginGraphSnapshot, RuntimeKind, RuntimeTargetRow, SnapshotData,
        TracePage,
    };

    #[cfg(unix)]
    #[test]
    fn discovers_live_socket_and_reaps_dead_pid_socket() {
        let dir = tempfile::tempdir().unwrap();
        let live_path = dir.path().join(format!("cli-{}.sock", std::process::id()));
        let _listener = InspectSocketIo::bind_private(&live_path).unwrap();
        let mode = std::fs::metadata(&live_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let stale_path = dir.path().join("mcp-999999.sock");
        std::fs::write(&stale_path, b"").unwrap();

        let live = InspectSocketIo::discover_live_sockets(dir.path());
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].1, live_path);
        assert!(!stale_path.exists());
    }

    #[test]
    fn post_mortem_snapshot_round_trips_as_offline_read_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.snapshot.json");
        let archive = PostMortemArchive(PostMortemSnapshot {
            runtime: RuntimeTargetRow {
                id: "cli-42".into(),
                kind: RuntimeKind::Cli,
                label: "CLI".into(),
                target_profile: "cli".into(),
                sdk_revision: "0.0.35".into(),
                pid: 42,
                status: ConnectionStatus::Connected,
                read_only: false,
            },
            graph: PluginGraphSnapshot::default(),
            snapshot: SnapshotData {
                id: "postmortem-cli-42".into(),
                trace_sequence: 5,
                entities: Vec::new(),
                resources: Vec::new(),
                byte_size: 0,
            },
            trace: TracePage::default(),
        });
        InspectSocketIo::save_post_mortem(&path, &archive).unwrap();
        let loaded = InspectSocketIo::load_post_mortem(&path).unwrap();
        assert_eq!(loaded.runtime.status, ConnectionStatus::OfflineSnapshot);
        assert!(loaded.runtime.read_only);
        assert_eq!(loaded.snapshot.trace_sequence, 5);
    }

    #[cfg(unix)]
    #[test]
    fn load_post_mortem_rejects_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.snapshot.json");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let fifo_err = InspectSocketIo::load_post_mortem(&fifo).unwrap_err();
        assert!(fifo_err.contains("regular file"));

        let real = dir.path().join("real.snapshot.json");
        std::fs::write(&real, b"{}").unwrap();
        let link = dir.path().join("link.snapshot.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let link_err = InspectSocketIo::load_post_mortem(&link).unwrap_err();
        assert!(link_err.contains("regular file"));
    }
}
