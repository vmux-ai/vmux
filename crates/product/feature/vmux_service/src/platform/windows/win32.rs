use core::ffi::c_void;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use tokio::task;
use vmux_job::process::Reaper;
use vmux_profile::ServicePaths;

use super::pipe_codec::WindowsNamedPipe;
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

impl WideNullString {
    fn from_str(value: &str) -> io::Result<Self> {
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

    fn as_ptr(&self) -> *const u16 {
        self.0.as_ptr()
    }
}

pub(super) struct Win32Process(pub(super) i32);

impl Win32Process {
    pub(super) fn is_alive(&self) -> bool {
        let Ok(pid) = u32::try_from(self.0) else {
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

    pub(super) fn terminate(&self) -> io::Result<()> {
        if self.0 <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        let pid = self.0 as u32;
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

    pub(super) fn spawn_detached(binary: &Path) -> io::Result<Child> {
        let log_dir = ServicePaths::log_dir();
        let _ = fs::create_dir_all(&log_dir);
        let stderr = match File::create(ServicePaths::current().log()) {
            Ok(file) => Stdio::from(file),
            Err(error) => {
                tracing::warn!(%error, "could not create service log; stderr will be discarded");
                Stdio::null()
            }
        };
        let resolved = WindowsStartupSpec::resolve_binary(binary, Path::is_file);
        let mut command = Command::new(resolved);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr)
            .creation_flags(DETACHED_CREATION_FLAGS)
            .spawn()
    }
}

pub(super) struct Win32NamedPipe(WindowsNamedPipe);

impl Win32NamedPipe {
    pub(super) fn from_path(path: &Path) -> io::Result<Self> {
        WindowsNamedPipe::from_socket_or_pipe(path, ServicePaths::build_profile())
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
    }

    pub(super) fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        if WindowsNamedPipe::is_pipe_path(&path.to_string_lossy()) {
            let pipe = Self::from_path(path)?;
            let wide = WideNullString::from_str(pipe.0.as_str())?;
            if unsafe { WaitNamedPipeW(wide.as_ptr(), 0) } != 0 {
                return Ok(Some(true));
            }
            let error = io::Error::last_os_error();
            return match error.raw_os_error() {
                Some(ERROR_FILE_NOT_FOUND) => Ok(None),
                Some(ERROR_SEM_TIMEOUT) => Ok(Some(true)),
                _ => Err(error),
            };
        }
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(Some(true)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn connect(&self) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(self.0.as_str())
    }

    pub(super) fn connect_timeout(&self, timeout: Duration) -> io::Result<File> {
        let wide = WideNullString::from_str(self.0.as_str())?;
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        let wait_ms = millis.clamp(1, u32::MAX - 1);
        if unsafe { WaitNamedPipeW(wide.as_ptr(), wait_ms) } == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_SEM_TIMEOUT) {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for Windows named pipe",
                ));
            }
            return Err(error);
        }
        self.connect()
    }
}

pub(super) struct Win32FileLock {
    path: PathBuf,
}

impl Win32FileLock {
    pub(super) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    pub(super) fn apply_flags(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    pub(super) fn acquire(&self) -> io::Result<AuthFileLock> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        let name = self
            .path
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("auth");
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
        Ok(AuthFileLock(lock_file))
    }
}

pub(super) struct Win32Console(isize);

impl Win32Console {
    pub(super) fn is_tty() -> bool {
        let stdin = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
        let stdout = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
        if stdin.is_null()
            || stdout.is_null()
            || (stdin as isize) == INVALID_HANDLE_VALUE
            || (stdout as isize) == INVALID_HANDLE_VALUE
        {
            return false;
        }
        let (mut in_mode, mut out_mode) = (0u32, 0u32);
        unsafe {
            GetConsoleMode(stdin, &mut in_mode) != 0 && GetConsoleMode(stdout, &mut out_mode) != 0
        }
    }

    pub(super) fn enter_raw() -> Result<RawStdinGuard, String> {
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
        Ok(RawStdinGuard {
            handle: Self(stdin as isize).0,
            original_mode,
        })
    }

    pub(super) async fn read_raw(_guard: &RawStdinGuard) -> Option<Vec<u8>> {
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
    }
}

pub(super) struct WindowsStartupAgent {
    profile: String,
}

impl WindowsStartupAgent {
    pub(super) fn current() -> Self {
        Self::for_profile(ServicePaths::build_profile())
    }

    pub(super) fn for_profile(profile: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
        }
    }

    pub(super) fn install(&self, binary_path: &Path) -> io::Result<PathBuf> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let resolved = WindowsStartupSpec::resolve_binary(binary_path, Path::is_file);
        let spec = WindowsStartupSpec::for_profile(&self.profile, &resolved);
        let entry = WindowsRunKeyEntry::try_from(&spec)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        Self::run_reg(&entry.reg_add_args())?;
        Ok(WindowsRunKeyEntry::display_target_for(&entry.value_name))
    }

    pub(super) fn uninstall(&self) -> io::Result<PathBuf> {
        let value_name = WindowsStartupSpec::value_name_for_profile(&self.profile);
        let args = WindowsRunKeyEntry::reg_delete_args_for(&value_name)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let _ = Self::run_reg(&args);
        Ok(WindowsRunKeyEntry::display_target_for(&value_name))
    }

    pub(super) fn ensure_running(&self, binary_path: &Path) -> io::Result<()> {
        let _ = self.install(binary_path)?;
        Reaper::start(Win32Process::spawn_detached(binary_path)?)?;
        Ok(())
    }

    pub(super) fn exec_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        let escaped = log_path.to_string_lossy().replace('\'', "''");
        let command = if follow {
            format!("Get-Content -LiteralPath '{escaped}' -Tail 40 -Wait")
        } else {
            format!("Get-Content -LiteralPath '{escaped}' -Tail 40")
        };
        let status = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &command])
            .status()?;
        Ok(status.code().unwrap_or(1))
    }

    fn run_reg(args: &[String]) -> io::Result<()> {
        let status = Command::new("reg.exe")
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !status.success() {
            tracing::warn!(?args, code = ?status.code(), "reg.exe exited nonzero");
        }
        Ok(())
    }
}
