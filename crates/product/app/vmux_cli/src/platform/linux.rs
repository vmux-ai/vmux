#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;
#[cfg(feature = "runtime")]
use std::os::unix::fs::PermissionsExt;
#[cfg(feature = "runtime")]
use std::os::unix::process::CommandExt;
#[cfg(feature = "runtime")]
use std::path::Path;
#[cfg(feature = "runtime")]
use std::process::{Command, Stdio};

#[cfg(feature = "runtime")]
use crate::desktop_launch::{LINUX_DESKTOP_ENTRY_ID, LinuxDesktopSearch};

#[cfg(feature = "runtime")]
use super::CliEnvConfig;
use super::CliPlatform;
#[cfg(feature = "runtime")]
use super::unix::UnixPlatform;

pub(crate) struct Platform;

impl CliPlatform for Platform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>> {
        #[cfg(feature = "runtime")]
        {
            UnixPlatform::select_interactive(label, values)
        }
        #[cfg(not(feature = "runtime"))]
        {
            let _ = (label, values);
            None
        }
    }

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions) {
        UnixPlatform::apply_nonblocking_read_flags(options);
    }

    #[cfg(feature = "runtime")]
    fn open_app(env: &CliEnvConfig) -> io::Result<()> {
        let search = LinuxDesktopSearch {
            env_override: env.desktop_app.clone(),
            current_exe_dir: std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf)),
            path_entries: vmux_path::Executable::system_path_env()
                .map(|raw| std::env::split_paths(&raw).collect())
                .unwrap_or_default(),
        };
        let is_executable = |path: &Path| {
            std::fs::metadata(path)
                .map(|metadata| metadata.is_file() && (metadata.permissions().mode() & 0o111 != 0))
                .unwrap_or(false)
        };
        let executable = if let Some(override_path) = search.explicit_override() {
            if !is_executable(&override_path) {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "VMUX_DESKTOP_APP is not an executable file: {}",
                        override_path.display()
                    ),
                ));
            }
            Some(override_path)
        } else {
            search.resolve(is_executable)
        };
        if let Some(executable) = executable {
            let mut command = Command::new(&executable);
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            unsafe {
                command.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            command.spawn()?;
            return Ok(());
        }
        match Command::new("gtk-launch")
            .arg(LINUX_DESKTOP_ENTRY_ID)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(io::Error::other(format!(
                "vmux-desktop not found and gtk-launch {LINUX_DESKTOP_ENTRY_ID} exited with {status}"
            ))),
            Err(error) => Err(io::Error::new(
                error.kind(),
                format!(
                    "vmux-desktop not found and failed to run gtk-launch {LINUX_DESKTOP_ENTRY_ID}: {error}"
                ),
            )),
        }
    }
}
