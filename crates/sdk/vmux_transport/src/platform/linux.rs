use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

use crate::local_endpoint::{HostName, LinuxExeRequirement, PeerCredentials};

use super::TransportPlatform;

pub(crate) struct Host;

impl TransportPlatform for Host {
    fn code_requirement(path: &Path) -> io::Result<String> {
        let canonical = std::fs::canonicalize(path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "trusted executable path must be a regular file",
            ));
        }
        let path_text = canonical.to_str().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "trusted executable path is not valid UTF-8",
            )
        })?;
        let requirement =
            LinuxExeRequirement::new(metadata.dev(), metadata.ino(), path_text.to_string())?;
        Ok(requirement.to_string())
    }

    fn verify_peer_code(stream: &UnixStream, requirement: &str) -> io::Result<bool> {
        let expected = LinuxExeRequirement::try_from(requirement)?;
        let credentials = Self::peer_cred(stream)?;
        let Some(pid) = credentials.pid else {
            return Ok(false);
        };
        let proc_exe = PathBuf::from(format!("/proc/{pid}/exe"));
        let Ok(target) = std::fs::read_link(&proc_exe) else {
            return Ok(false);
        };
        let Ok(metadata) = std::fs::metadata(&proc_exe) else {
            return Ok(false);
        };
        if !metadata.is_file() {
            return Ok(false);
        }
        let Some(target_text) = target.to_str() else {
            return Ok(false);
        };
        let Ok(candidate) =
            LinuxExeRequirement::new(metadata.dev(), metadata.ino(), target_text.to_string())
        else {
            return Ok(false);
        };
        Ok(expected.matches(&candidate))
    }

    fn current_euid() -> Option<u32> {
        Some(unsafe { libc::geteuid() })
    }

    fn host_name() -> Option<String> {
        let mut buffer = [0u8; 256];
        let status =
            unsafe { libc::gethostname(buffer.as_mut_ptr().cast::<libc::c_char>(), buffer.len()) };
        if status == 0 {
            buffer[255] = 0;
            if let Ok(name) = HostName::try_from(&buffer[..]) {
                return Some(String::from(name));
            }
        }
        let mut info: libc::utsname = unsafe { std::mem::zeroed() };
        if unsafe { libc::uname(&mut info) } == 0 {
            let raw = unsafe {
                std::slice::from_raw_parts(info.nodename.as_ptr().cast::<u8>(), info.nodename.len())
            };
            return HostName::try_from(raw).ok().map(String::from);
        }
        None
    }

    fn connect_socket(
        path: &Path,
    ) -> impl std::future::Future<Output = io::Result<UnixStream>> + Send {
        let path = path.to_path_buf();
        async move { UnixStream::connect(path).await }
    }

    fn split_socket(stream: UnixStream) -> (OwnedReadHalf, OwnedWriteHalf) {
        stream.into_split()
    }

    fn peer_cred(stream: &UnixStream) -> io::Result<PeerCredentials> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: u32::MAX,
            gid: u32::MAX,
        };
        let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let status = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut length,
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error());
        }
        if length as usize != std::mem::size_of::<libc::ucred>() {
            return Err(io::Error::other("invalid Linux SO_PEERCRED payload"));
        }
        let pid = (cred.pid > 0).then_some(cred.pid as u32);
        Ok(PeerCredentials {
            uid: cred.uid,
            gid: Some(cred.gid),
            pid,
        })
    }
}
