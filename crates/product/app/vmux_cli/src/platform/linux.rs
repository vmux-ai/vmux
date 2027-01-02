use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};
use vmux_path::SystemPathEnv;

use super::CliEnvConfig;
use crate::desktop_launch::{LINUX_DESKTOP_ENTRY_ID, LinuxDesktopSearch};

pub(crate) struct PlatformCliPlugin;

impl Plugin for PlatformCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, open_app);
    }
}

fn open_app(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    env_config: Res<CliEnvConfig>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "app.open" {
            continue;
        }
        let result = (|| -> io::Result<()> {
            let search = LinuxDesktopSearch {
                env_override: env_config.desktop_app.clone(),
                current_exe_dir: env::current_exe()
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf)),
                path_entries: Option::<OsString>::from(SystemPathEnv)
                    .map(|raw| env::split_paths(&raw).collect())
                    .unwrap_or_default(),
            };
            let is_executable = |path: &Path| {
                fs::metadata(path)
                    .map(|metadata| {
                        metadata.is_file() && (metadata.permissions().mode() & 0o111 != 0)
                    })
                    .unwrap_or(false)
            };
            let executable = if let Some(override_path) = Option::<PathBuf>::from(&search) {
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
                Vec::<PathBuf>::from(&search)
                    .into_iter()
                    .find(|candidate| is_executable(candidate))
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
        })();
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}
