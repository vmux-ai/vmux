#[cfg(feature = "runtime")]
use std::env;
#[cfg(feature = "runtime")]
use std::ffi::OsString;
#[cfg(feature = "runtime")]
use std::fs::OpenOptions;
#[cfg(feature = "runtime")]
use std::io;
use std::io::Write;
#[cfg(feature = "runtime")]
use std::os::windows::fs::OpenOptionsExt;
#[cfg(feature = "runtime")]
use std::os::windows::process::CommandExt;
#[cfg(feature = "runtime")]
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(feature = "runtime")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "runtime")]
use bevy_ecs::prelude::*;
#[cfg(feature = "runtime")]
use vmux_ecs::cli::{CliInvocation, CliOutcome};
#[cfg(feature = "runtime")]
use vmux_path::SystemPathEnv;

use super::InteractiveSelection;
#[cfg(feature = "runtime")]
use super::{CliEnvConfig, NonblockingReadFlags};
#[cfg(feature = "runtime")]
use crate::desktop_launch::WindowsDesktopSearch;

#[cfg(feature = "runtime")]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(feature = "runtime")]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(feature = "runtime")]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

impl From<(&str, &[String])> for InteractiveSelection {
    fn from((label, values): (&str, &[String])) -> Self {
        if values.is_empty() {
            return Self(None);
        }
        let prompt = format!("{label}> ");
        let Ok(mut child) = Command::new("fzf")
            .args([
                "--prompt",
                &prompt,
                "--height=40%",
                "--reverse",
                "--no-multi",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
        else {
            return Self(None);
        };
        if let Some(mut stdin) = child.stdin.take() {
            let input = format!("{}\n", values.join("\n"));
            let _ = stdin.write_all(input.as_bytes());
        }
        let Ok(output) = child.wait_with_output() else {
            return Self(None);
        };
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let picked = stdout.trim();
            return Self(
                match values
                    .iter()
                    .find(|value| value.as_str() == picked)
                    .cloned()
                {
                    Some(found) => Some(Ok(found)),
                    None => Some(Err("prompt canceled".into())),
                },
            );
        }
        if matches!(output.status.code(), Some(1 | 130)) {
            return Self(Some(Err("prompt canceled".into())));
        }
        Self(None)
    }
}

#[cfg(feature = "runtime")]
impl From<&mut OpenOptions> for NonblockingReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        Self(())
    }
}

#[cfg(feature = "runtime")]
pub(crate) struct PlatformCliPlugin;

#[cfg(feature = "runtime")]
impl Plugin for PlatformCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, open_app);
    }
}

#[cfg(feature = "runtime")]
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
            let search = WindowsDesktopSearch {
                env_override: env_config.desktop_app.clone(),
                current_exe_dir: env::current_exe()
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf)),
                local_app_data: env_config.local_app_data.clone(),
                path_entries: Option::<OsString>::from(SystemPathEnv)
                    .map(|raw| env::split_paths(&raw).collect())
                    .unwrap_or_default(),
            };
            let executable = if let Some(override_path) = Option::<PathBuf>::from(&search) {
                if !override_path.is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "VMUX_DESKTOP_APP does not point to an existing file: {}",
                            override_path.display()
                        ),
                    ));
                }
                override_path
            } else if let Some(found) = Vec::<PathBuf>::from(&search)
                .into_iter()
                .find(|path| path.is_file())
            {
                found
            } else {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    r"could not locate vmux_desktop.exe or Vmux.exe (checked VMUX_DESKTOP_APP, sibling directory, %LOCALAPPDATA%\Programs\Vmux\Vmux.exe, and PATH)",
                ));
            };
            Command::new(&executable)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS)
                .spawn()?;
            Ok(())
        })();
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}
