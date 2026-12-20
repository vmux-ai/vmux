#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};

use crate::LoginShellEnvironment;

pub(crate) struct PtySpawn;

impl PtySpawn {
    pub(crate) fn build_command(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String> {
        #[cfg(unix)]
        let mut cmd = if cwd.is_empty() {
            let mut cmd = CommandBuilder::new(command);
            cmd.args(args);
            cmd
        } else {
            let executable = Self::resolve_executable(command, cwd, env)?;
            let original_home = env
                .iter()
                .rev()
                .find(|(name, _)| name == "HOME")
                .map(|(_, value)| value.clone())
                .or_else(|| {
                    let paths = vmux_profile::ProfilePaths::current();
                    if paths.isolated() {
                        Some(paths.tool_home().to_string_lossy().into_owned())
                    } else {
                        std::env::var("HOME").ok()
                    }
                });
            let mut cmd = CommandBuilder::new("/bin/sh");
            cmd.arg("-c");
            cmd.arg(
                "if [ \"$1\" = 1 ]; then export HOME=\"$2\"; else unset HOME; fi; shift 2; exec \"$@\"",
            );
            cmd.arg("vmux-cwd");
            cmd.arg(if original_home.is_some() { "1" } else { "0" });
            cmd.arg(original_home.as_deref().unwrap_or_default());
            cmd.arg(executable);
            cmd.args(args);
            cmd.cwd(cwd);
            cmd
        };
        #[cfg(not(unix))]
        let mut cmd = {
            let mut cmd = CommandBuilder::new(command);
            cmd.args(args);
            if !cwd.is_empty() {
                let cwd_path = Path::new(cwd);
                if !cwd_path.is_dir() {
                    return Err(format!("cwd is not a directory: {cwd}"));
                }
                cmd.cwd(cwd_path);
            }
            cmd
        };
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolated() {
            let _ = std::fs::create_dir_all(paths.tool_home());
        }
        LoginShellEnvironment::apply_pty_isolation(&mut cmd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("LC_CTYPE", "UTF-8");
        for (key, value) in env {
            cmd.env(key, value);
        }
        #[cfg(unix)]
        if !cwd.is_empty() {
            cmd.env("HOME", cwd);
        }
        Ok(cmd)
    }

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
