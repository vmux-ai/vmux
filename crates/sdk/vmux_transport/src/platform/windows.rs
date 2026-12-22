use std::ffi::c_void;
use std::future::Future;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::Duration;

use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

use crate::local_endpoint::{HostName, NamedPipeAddress, PeerCredentials, WindowsImageRequirement};

use super::TransportPlatform;

const COMPUTER_NAME_DNS_HOSTNAME: u32 = 1;
const ERROR_MORE_DATA: i32 = 234;
const ERROR_PIPE_BUSY: i32 = 231;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const PIPE_BUSY_RETRIES: usize = 50;
const PIPE_BUSY_RETRY_DELAY: Duration = Duration::from_millis(10);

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
        let requirement = WindowsImageRequirement::try_from(canonical.as_path())?;
        Ok(requirement.to_string())
    }

    fn verify_peer_code(stream: &NamedPipeClient, requirement: &str) -> io::Result<bool> {
        let expected = WindowsImageRequirement::try_from(requirement)?;
        let credentials = Self::peer_cred(stream)?;
        let Some(pid) = credentials.pid else {
            return Ok(false);
        };
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return Ok(false);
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
            return Ok(false);
        };
        let Ok(candidate) = WindowsImageRequirement::from_image_path(&image_path) else {
            return Ok(false);
        };
        Ok(expected.matches(&candidate))
    }

    fn current_euid() -> Option<u32> {
        None
    }

    fn host_name() -> Option<String> {
        let mut size = 256u32;
        let mut buffer = vec![0u16; size as usize];
        let ok = unsafe {
            GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, buffer.as_mut_ptr(), &mut size)
        };
        if ok != 0 {
            let count = (size as usize).min(buffer.len());
            return HostName::try_from(&buffer[..count]).ok().map(String::from);
        }
        if io::Error::last_os_error().raw_os_error() == Some(ERROR_MORE_DATA) && size > 0 {
            buffer.resize(size as usize, 0);
            let retry_ok = unsafe {
                GetComputerNameExW(COMPUTER_NAME_DNS_HOSTNAME, buffer.as_mut_ptr(), &mut size)
            };
            if retry_ok != 0 {
                let count = (size as usize).min(buffer.len());
                return HostName::try_from(&buffer[..count]).ok().map(String::from);
            }
        }
        None
    }

    fn connect_socket(path: &Path) -> impl Future<Output = io::Result<NamedPipeClient>> + Send {
        let address = NamedPipeAddress::try_from(path);
        async move {
            let pipe = address?;
            let mut attempts = 0;
            loop {
                match ClientOptions::new().open(pipe.as_str()) {
                    Ok(client) => return Ok(client),
                    Err(error)
                        if error.raw_os_error() == Some(ERROR_PIPE_BUSY)
                            && attempts < PIPE_BUSY_RETRIES =>
                    {
                        attempts += 1;
                        tokio::time::sleep(PIPE_BUSY_RETRY_DELAY).await;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
    }

    fn split_socket(
        stream: NamedPipeClient,
    ) -> (ReadHalf<NamedPipeClient>, WriteHalf<NamedPipeClient>) {
        tokio::io::split(stream)
    }

    fn peer_cred(stream: &NamedPipeClient) -> io::Result<PeerCredentials> {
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
        Ok(PeerCredentials {
            uid: 0,
            gid: None,
            pid: Some(resolved),
        })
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
