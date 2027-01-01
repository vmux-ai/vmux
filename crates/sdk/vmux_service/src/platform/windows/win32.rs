use core::ffi::c_void;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::task;
use vmux_profile::{BUILD_PROFILE, ServicePaths};

use super::super::{
    ConnectedLocalStream, DetachedServiceChild, EnteredRawStdin, LockedAuthorizationFile,
    NonblockingLockFlags, RawStdinRead, ServiceLogsExecuted, SocketProbe, StdinIsTty,
};
use super::pipe_codec::{WINDOWS_NAMED_PIPE_PREFIX, WindowsNamedPipe};
use super::startup_spec::{
    CREATE_NO_WINDOW, DETACHED_CREATION_FLAGS, WindowsRunKeyEntry, WindowsStartupSpec,
};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const STILL_ACTIVE: u32 = 259;
const ERROR_FILE_NOT_FOUND: i32 = 2;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_INVALID_PARAMETER: i32 = 87;
const ERROR_SEM_TIMEOUT: i32 = 121;
const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
const ENABLE_LINE_INPUT: u32 = 0x0002;
const ENABLE_ECHO_INPUT: u32 = 0x0004;
const INVALID_HANDLE_VALUE: isize = -1;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(
        dw_desired_access: u32,
        b_inherit_handle: i32,
        dw_process_id: u32,
    ) -> *mut c_void;

    fn GetExitCodeProcess(h_process: *mut c_void, lp_exit_code: *mut u32) -> i32;

    fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;

    fn CloseHandle(h_object: *mut c_void) -> i32;

    fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;

    fn GetStdHandle(n_std_handle: u32) -> *mut c_void;

    fn GetConsoleMode(h_console_handle: *mut c_void, lp_mode: *mut u32) -> i32;

    fn SetConsoleMode(h_console_handle: *mut c_void, dw_mode: u32) -> i32;
}

struct HandleGuard(*mut c_void);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() && (self.0 as isize) != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(crate) struct AuthFileLock(File);

impl Drop for AuthFileLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

pub(crate) struct RawStdinGuard {
    handle: isize,
    original_mode: u32,
}

impl Drop for RawStdinGuard {
    fn drop(&mut self) {
        if self.handle != 0 && self.handle != INVALID_HANDLE_VALUE {
            unsafe {
                let _ = SetConsoleMode(self.handle as *mut c_void, self.original_mode);
            }
        }
    }
}

struct WideNullString(Vec<u16>);

impl TryFrom<&str> for WideNullString {
    type Error = io::Error;

    fn try_from(value: &str) -> io::Result<Self> {
        if value.contains('\0') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows string contains interior nul",
            ));
        }
        let mut units: Vec<u16> = value.encode_utf16().collect();
        units.push(0);
        Ok(Self(units))
    }
}

pub(super) struct Win32Process(pub(super) i32);

impl From<Win32Process> for bool {
    fn from(process: Win32Process) -> Self {
        let Ok(pid) = u32::try_from(process.0) else {
            return false;
        };
        if pid == 0 {
            return false;
        }
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED);
        }
        let guard = HandleGuard(raw);
        let mut exit_code: u32 = 0;
        let ok = unsafe { GetExitCodeProcess(guard.0, &mut exit_code) };
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

impl TryFrom<Win32Process> for () {
    type Error = io::Error;

    fn try_from(process: Win32Process) -> io::Result<Self> {
        if process.0 <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        let pid = process.0 as u32;
        let raw = unsafe {
            OpenProcess(
                PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if raw.is_null() {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER) {
                return Ok(());
            }
            return Err(error);
        }
        let guard = HandleGuard(raw);
        let mut exit_code: u32 = 0;
        if unsafe { GetExitCodeProcess(guard.0, &mut exit_code) } != 0 && exit_code != STILL_ACTIVE
        {
            return Ok(());
        }
        if unsafe { TerminateProcess(guard.0, 1) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if unsafe { GetExitCodeProcess(guard.0, &mut exit_code) } != 0 && exit_code != STILL_ACTIVE
        {
            return Ok(());
        }
        Err(error)
    }
}

impl TryFrom<&Path> for DetachedServiceChild {
    type Error = io::Error;

    fn try_from(binary: &Path) -> io::Result<Self> {
        let log_dir = ServicePaths::from(()).log_dir;
        let _ = fs::create_dir_all(&log_dir);
        let stderr = match File::create(ServicePaths::from(()).log) {
            Ok(file) => Stdio::from(file),
            Err(error) => {
                tracing::warn!(%error, "could not create service log; stderr will be discarded");
                Stdio::null()
            }
        };
        let resolved = WindowsStartupSpec::from(("", binary, Path::is_file)).binary;
        let mut command = Command::new(resolved);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .creation_flags(DETACHED_CREATION_FLAGS)
            .spawn()
            .map(Self)
    }
}

struct Win32NamedPipe(WindowsNamedPipe);

impl TryFrom<&Path> for Win32NamedPipe {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        WindowsNamedPipe::try_from((path, BUILD_PROFILE))
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }
}

impl TryFrom<&Win32NamedPipe> for File {
    type Error = io::Error;

    fn try_from(pipe: &Win32NamedPipe) -> io::Result<Self> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(pipe.0.0.as_str())
    }
}

impl TryFrom<&Path> for SocketProbe {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        if path
            .to_string_lossy()
            .starts_with(WINDOWS_NAMED_PIPE_PREFIX)
        {
            let pipe = Win32NamedPipe::try_from(path)?;
            let wide = WideNullString::try_from(pipe.0.0.as_str())?;
            if unsafe { WaitNamedPipeW(wide.0.as_ptr(), 0) } != 0 {
                return Ok(Self(Some(true)));
            }
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(ERROR_FILE_NOT_FOUND) => Ok(Self(None)),
                Some(ERROR_SEM_TIMEOUT) => Ok(Self(Some(true))),
                _ => Err(error),
            };
        }
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(Self(Some(true))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }
}

impl TryFrom<&Path> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        File::try_from(&Win32NamedPipe::try_from(path)?).map(Self)
    }
}

impl TryFrom<(&Path, Duration)> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from((path, timeout): (&Path, Duration)) -> io::Result<Self> {
        let pipe = Win32NamedPipe::try_from(path)?;
        let wide = WideNullString::try_from(pipe.0.0.as_str())?;
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        let wait_ms = millis.clamp(1, u32::MAX - 1);
        if unsafe { WaitNamedPipeW(wide.0.as_ptr(), wait_ms) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_SEM_TIMEOUT) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for Windows named pipe",
                ));
            }
            return Err(error);
        }
        File::try_from(&pipe).map(Self)
    }
}

impl From<&mut OpenOptions> for NonblockingLockFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

impl TryFrom<&Path> for LockedAuthorizationFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or("auth");
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&lock_path)?;
        let metadata = lock_file.metadata()?;
        if !metadata.is_file() || (metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "authorization lock path must be a regular file",
            ));
        }
        lock_file.lock()?;
        Ok(Self(AuthFileLock(lock_file)))
    }
}

impl From<()> for StdinIsTty {
    fn from((): ()) -> Self {
        let stdin = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if stdin.is_null()
            || stdout.is_null()
            || (stdin as isize) == INVALID_HANDLE_VALUE
            || (stdout as isize) == INVALID_HANDLE_VALUE
        {
            return Self(false);
        }
        let (mut in_mode, mut out_mode) = (0u32, 0u32);
        Self(unsafe {
            GetConsoleMode(stdin, &mut in_mode) != 0 && GetConsoleMode(stdout, &mut out_mode) != 0
        })
    }
}

impl TryFrom<()> for EnteredRawStdin {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        let stdin = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        if stdin.is_null() || (stdin as isize) == INVALID_HANDLE_VALUE {
            return Err("cannot acquire Windows console stdin handle".to_string());
        }
        let mut original_mode = 0u32;
        if unsafe { GetConsoleMode(stdin, &mut original_mode) } == 0 {
            return Err(format!(
                "cannot read console mode: {}",
                io::Error::last_os_error()
            ));
        }
        let raw_mode =
            original_mode & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT);
        if unsafe { SetConsoleMode(stdin, raw_mode) } == 0 {
            return Err(format!(
                "cannot enter raw console mode: {}",
                io::Error::last_os_error()
            ));
        }
        Ok(Self(RawStdinGuard {
            handle: stdin as isize,
            original_mode,
        }))
    }
}

impl<'a> From<&'a RawStdinGuard> for RawStdinRead<'a> {
    fn from(_guard: &'a RawStdinGuard) -> Self {
        Self(Box::pin(async move {
            task::spawn_blocking(|| {
                let mut buf = [0u8; 256];
                match io::stdin().read(&mut buf) {
                    Ok(n) if n > 0 => Some(buf[..n].to_vec()),
                    _ => None,
                }
            })
            .await
            .ok()
            .flatten()
        }))
    }
}

pub(super) struct WindowsStartupAgent {
    pub(super) profile: String,
}

impl TryFrom<&WindowsRunKeyEntry> for () {
    type Error = io::Error;

    fn try_from(entry: &WindowsRunKeyEntry) -> io::Result<Self> {
        let args = Vec::<String>::from(entry);
        let status = Command::new("reg.exe")
            .args(&args)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !status.success() {
            tracing::warn!(?args, code = ?status.code(), "reg.exe exited nonzero");
        }
        Ok(())
    }
}

impl TryFrom<WindowsStartupSpec> for PathBuf {
    type Error = io::Error;

    fn try_from(spec: WindowsStartupSpec) -> io::Result<Self> {
        fs::create_dir_all(ServicePaths::from(()).dir)?;
        fs::create_dir_all(ServicePaths::from(()).log_dir)?;
        let entry = WindowsRunKeyEntry::try_from(&spec)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        <()>::try_from(&entry)?;
        Ok(Self::from(&entry))
    }
}

impl TryFrom<(&Path, bool)> for ServiceLogsExecuted {
    type Error = io::Error;

    fn try_from((log_path, follow): (&Path, bool)) -> io::Result<Self> {
        let escaped = log_path.to_string_lossy().replace('\'', "''");
        let command = if follow {
            format!("Get-Content -LiteralPath '{escaped}' -Tail 40 -Wait")
        } else {
            format!("Get-Content -LiteralPath '{escaped}' -Tail 40")
        };
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &command])
            .status()?;
        Ok(Self(status.code().unwrap_or(1)))
    }
}
