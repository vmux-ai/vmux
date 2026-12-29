use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::Duration;

use tokio::io as tokio_io;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use tokio::time;

use crate::local_endpoint::{HostName, NamedPipeAddress, PeerCredentials, WindowsImageRequirement};

use super::{
    CodeRequirementText, CurrentEuid, LocalHostName, LocalPeerCredentials, PeerCodeVerification,
    PlatformQuery, SocketConnectFuture, SplitLocalSocket,
};

const COMPUTER_NAME_DNS_HOSTNAME: u32 = 1;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_PIPE_BUSY: i32 = 231;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PIPE_BUSY_RETRIES: usize = 50;
const PIPE_BUSY_RETRY_DELAY: Duration = Duration::from_millis(10);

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
        let requirement = WindowsImageRequirement::try_from(canonical.as_path())?;
        Ok(Self(requirement.to_string()))
    }
}

impl TryFrom<(&NamedPipeClient, &str)> for PeerCodeVerification {
    type Error = io::Error;

    fn try_from((stream, requirement): (&NamedPipeClient, &str)) -> io::Result<Self> {
        let expected = WindowsImageRequirement::try_from(requirement)?;
        let credentials = LocalPeerCredentials::try_from(stream)?.0;
        let Some(pid) = credentials.pid else {
            return Ok(Self(false));
        };
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return Ok(Self(false));
        }
        let handle = ProcessHandle(raw);
        let mut capacity = 512u32;
        let mut buffer = vec![0u16; capacity as usize];
        let image_path = loop {
            let mut size = capacity;
            let ok =
                unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut size) };
            if ok != 0 {
                let count = (size as usize).min(buffer.len());
                let decoded = String::from_utf16(&buffer[..count])
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                break Some(decoded);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_MORE_DATA) && capacity < 32_768 {
                capacity = capacity.saturating_mul(2);
                buffer.resize(capacity as usize, 0);
                continue;
            }
            break None;
        };
        let Some(image_path) = image_path else {
            return Ok(Self(false));
        };
        let Ok(candidate) = WindowsImageRequirement::try_from(Path::new(&image_path)) else {
            return Ok(Self(false));
        };
        Ok(Self(
            expected
                .image_path
                .eq_ignore_ascii_case(&candidate.image_path),
        ))
    }
}

impl From<PlatformQuery> for CurrentEuid {
    fn from(_: PlatformQuery) -> Self {
        Self(None)
    }
}

impl From<PlatformQuery> for LocalHostName {
    fn from(_: PlatformQuery) -> Self {
        let mut size = 256u32;
        let mut buffer = vec![0u16; size as usize];
        let ok = unsafe {
            GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, buffer.as_mut_ptr(), &mut size)
        };
        if ok != 0 {
            let count = (size as usize).min(buffer.len());
            return Self(HostName::try_from(&buffer[..count]).ok().map(String::from));
        }
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA) && size > 0 {
            buffer.resize(size as usize, 0);
            let retry_ok = unsafe {
                GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, buffer.as_mut_ptr(), &mut size)
            };
            if retry_ok != 0 {
                let count = (size as usize).min(buffer.len());
                return Self(HostName::try_from(&buffer[..count]).ok().map(String::from));
            }
        }
        Self(None)
    }
}

impl From<&Path> for SocketConnectFuture {
    fn from(path: &Path) -> Self {
        let address = NamedPipeAddress::try_from(path);
        Self(Box::pin(async move {
            let pipe = address?;
            let mut attempts = 0;
            loop {
                match ClientOptions::new().open(pipe.as_ref()) {
                    Ok(client) => return Ok(client),
                    Err(error)
                        if error.raw_os_error() == Some(ERROR_PIPE_BUSY)
                            && attempts < PIPE_BUSY_RETRIES =>
                    {
                        attempts += 1;
                        time::sleep(PIPE_BUSY_RETRY_DELAY).await;
                    }
                    Err(error) => return Err(error),
                }
            }
        }))
    }
}

impl From<NamedPipeClient> for SplitLocalSocket {
    fn from(stream: NamedPipeClient) -> Self {
        let (read, write) = tokio_io::split(stream);
        Self(read, write)
    }
}

impl TryFrom<&NamedPipeClient> for LocalPeerCredentials {
    type Error = io::Error;

    fn try_from(stream: &NamedPipeClient) -> io::Result<Self> {
        let handle = stream.as_raw_handle();
        let mut pid = 0u32;
        let resolved = if unsafe { GetNamedPipeServerProcessId(handle, &mut pid) } != 0 && pid != 0
        {
            pid
        } else if unsafe { GetNamedPipeClientProcessId(handle, &mut pid) } != 0 && pid != 0 {
            pid
        } else {
            return Err(io::Error::last_os_error());
        };
        Ok(Self(PeerCredentials {
            uid: 0,
            gid: None,
            pid: Some(resolved),
        }))
    }
}

struct ProcessHandle(*mut c_void);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: *mut c_void) -> i32;
    fn GetComputerNameExW(name_type: u32, buffer: *mut u16, size: *mut u32) -> i32;
    fn GetNamedPipeClientProcessId(pipe: *mut c_void, client_process_id: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: *mut c_void, server_process_id: *mut u32) -> i32;
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        process: *mut c_void,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
}
