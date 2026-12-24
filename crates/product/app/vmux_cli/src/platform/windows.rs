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
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(feature = "runtime")]
use crate::desktop_launch::WindowsDesktopSearch;

#[cfg(feature = "runtime")]
use super::CliEnvConfig;
use super::CliPlatform;

#[cfg(feature = "runtime")]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
#[cfg(feature = "runtime")]
const DETACHED_PROCESS: u32 = 0x0000_0008;
#[cfg(feature = "runtime")]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

pub(crate) struct Platform;

impl CliPlatform for Platform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>> {
        if values.is_empty() {
            return None;
        }
        let prompt = format!("{label}> ");
        let mut child = Command::new("fzf")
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
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let input = format!("{}\n", values.join("\n"));
            let _ = stdin.write_all(input.as_bytes());
        }
        let output = child.wait_with_output().ok()?;
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let picked = stdout.trim();
            return match values
                .iter()
                .find(|value| value.as_str() == picked)
                .cloned()
            {
                Some(found) => Some(Ok(found)),
                None => Some(Err("prompt canceled".into())),
            };
        }
        if matches!(output.status.code(), Some(1 | 130)) {
            return Some(Err("prompt canceled".into()));
        }
        None
    }

    #[cfg(feature = "runtime")]
    fn apply_nonblocking_read_flags(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    #[cfg(feature = "runtime")]
    fn open_app(env: &CliEnvConfig) -> io::Result<()> {
        let search = WindowsDesktopSearch {
            env_override: env.desktop_app.clone(),
            current_exe_dir: std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf)),
            local_app_data: env.local_app_data.clone(),
            path_entries: vmux_path::Executable::system_path_env()
                .map(|raw| std::env::split_paths(&raw).collect())
                .unwrap_or_default(),
        };
        let executable = if let Some(override_path) = search.explicit_override() {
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
        } else if let Some(found) = search.resolve(|path| path.is_file()) {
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
    }
}
