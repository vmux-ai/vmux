#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use portable_pty::{NativePtySystem, PtySize, PtySystem};

pub(crate) struct PtySpawn;

impl PtySpawn {
    pub(crate) fn open_pair(cols: u16, rows: u16) -> Result<portable_pty::PtyPair, String> {
        let pty_system = NativePtySystem::default();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let mut attempts = 0;
        loop {
            match pty_system.openpty(size) {
                Ok(pair) => return Ok(pair),
                Err(_) if attempts < 2 => {
                    attempts += 1;
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(format!("failed to open PTY: {error}")),
            }
        }
    }

    #[cfg(unix)]
    fn is_executable(path: &Path) -> bool {
        if path.is_dir() {
            return false;
        }
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
    }

    #[cfg(unix)]
    pub(crate) fn resolve_executable(
        command: &str,
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<std::path::PathBuf, String> {
        let command_path = Path::new(command);
        if command_path.is_absolute() || command.contains('/') {
            let candidate = if command_path.is_absolute() {
                command_path.to_path_buf()
            } else {
                Path::new(cwd).join(command_path)
            };
            return Self::is_executable(&candidate)
                .then_some(candidate)
                .ok_or_else(|| format!("unable to execute command: {command}"));
        }

        let path = env
            .iter()
            .rev()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| std::ffi::OsString::from(value))
            .or_else(|| std::env::var_os("PATH"))
            .ok_or_else(|| format!("unable to resolve command without PATH: {command}"))?;
        for path_entry in std::env::split_paths(&path) {
            let candidate = Path::new(cwd).join(path_entry).join(command_path);
            if Self::is_executable(&candidate) {
                return Ok(candidate);
            }
        }
        Err(format!("unable to resolve executable: {command}"))
    }
}
