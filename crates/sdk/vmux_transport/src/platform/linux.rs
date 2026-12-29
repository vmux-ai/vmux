use std::fs;
use std::io;
use std::mem;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::slice;

use tokio::net::UnixStream;

use crate::local_endpoint::{HostName, LinuxExeRequirement, PeerCredentials};

use super::{
    CodeRequirementText, CurrentEuid, LocalHostName, LocalPeerCredentials, PeerCodeVerification,
    PlatformQuery, SocketConnectFuture, SplitLocalSocket,
};

impl TryFrom<&Path> for CodeRequirementText {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let canonical = fs::canonicalize(path)?;
        let metadata = fs::metadata(&canonical)?;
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
            LinuxExeRequirement::try_from((metadata.dev(), metadata.ino(), path_text.to_string()))?;
        Ok(Self(requirement.to_string()))
    }
}

impl TryFrom<(&UnixStream, &str)> for PeerCodeVerification {
    type Error = io::Error;

    fn try_from((stream, requirement): (&UnixStream, &str)) -> io::Result<Self> {
        let expected = LinuxExeRequirement::try_from(requirement)?;
        let credentials = LocalPeerCredentials::try_from(stream)?.0;
        let Some(pid) = credentials.pid else {
            return Ok(Self(false));
        };
        let proc_exe = PathBuf::from(format!("/proc/{pid}/exe"));
        let Ok(target) = fs::read_link(&proc_exe) else {
            return Ok(Self(false));
        };
        let Ok(metadata) = fs::metadata(&proc_exe) else {
            return Ok(Self(false));
        };
        if !metadata.is_file() {
            return Ok(Self(false));
        }
        let Some(target_text) = target.to_str() else {
            return Ok(Self(false));
        };
        let Ok(candidate) = LinuxExeRequirement::try_from((
            metadata.dev(),
            metadata.ino(),
            target_text.to_string(),
        )) else {
            return Ok(Self(false));
        };
        Ok(Self(
            !candidate
                .path
                .ends_with(LinuxExeRequirement::DELETED_SUFFIX)
                && expected == candidate,
        ))
    }
}

impl From<PlatformQuery> for CurrentEuid {
    fn from(_: PlatformQuery) -> Self {
        Self(Some(unsafe { libc::geteuid() }))
    }
}

impl From<PlatformQuery> for LocalHostName {
    fn from(_: PlatformQuery) -> Self {
        let mut buffer = [0u8; 256];
        let status =
            unsafe { libc::gethostname(buffer.as_mut_ptr().cast::<libc::c_char>(), buffer.len()) };
        if status == 0 {
            buffer[255] = 0;
            if let Ok(name) = HostName::try_from(&buffer[..]) {
                return Self(Some(String::from(name)));
            }
        }
        let mut info: libc::utsname = unsafe { mem::zeroed() };
        if unsafe { libc::uname(&mut info) } == 0 {
            let raw = unsafe {
                slice::from_raw_parts(info.nodename.as_ptr().cast::<u8>(), info.nodename.len())
            };
            return Self(HostName::try_from(raw).ok().map(String::from));
        }
        Self(None)
    }
}

impl From<&Path> for SocketConnectFuture {
    fn from(path: &Path) -> Self {
        let path = path.to_path_buf();
        Self(Box::pin(async move { UnixStream::connect(path).await }))
    }
}

impl From<UnixStream> for SplitLocalSocket {
    fn from(stream: UnixStream) -> Self {
        let (read, write) = stream.into_split();
        Self(read, write)
    }
}

impl TryFrom<&UnixStream> for LocalPeerCredentials {
    type Error = io::Error;

    fn try_from(stream: &UnixStream) -> io::Result<Self> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: u32::MAX,
            gid: u32::MAX,
        };
        let mut length = mem::size_of::<libc::ucred>() as libc::socklen_t;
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
        if length as usize != mem::size_of::<libc::ucred>() {
            return Err(io::Error::other("invalid Linux SO_PEERCRED payload"));
        }
        let pid = (cred.pid > 0).then_some(cred.pid as u32);
        Ok(Self(PeerCredentials {
            uid: cred.uid,
            gid: Some(cred.gid),
            pid,
        }))
    }
}
