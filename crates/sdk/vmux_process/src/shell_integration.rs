use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};

use vmux_path::{AtomicPublication, BoundedRegular};

use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::platform::{CreatedDirectory, ExistingPath, NuDefaultConfigBase};
use crate::runtime::ProcessRuntimeError;

const BASH_RC: &str = include_str!("shell_integration/bash.sh");

const ZSH_ZSHENV: &str = r#"__vmux_zdotdir="$ZDOTDIR"
ZDOTDIR="${__VMUX_ZDOTDIR_ORIG:-$HOME}"
[ -r "$ZDOTDIR/.zshenv" ] && source "$ZDOTDIR/.zshenv"
if [[ -o interactive ]]; then
    __VMUX_ZDOTDIR_ORIG="$ZDOTDIR"
    ZDOTDIR="$__vmux_zdotdir"
fi
unset __vmux_zdotdir
"#;

const ZSH_ZPROFILE: &str = r#"__vmux_zdotdir="$ZDOTDIR"
ZDOTDIR="${__VMUX_ZDOTDIR_ORIG:-$HOME}"
[ -r "$ZDOTDIR/.zprofile" ] && source "$ZDOTDIR/.zprofile"
__VMUX_ZDOTDIR_ORIG="$ZDOTDIR"
ZDOTDIR="$__vmux_zdotdir"
unset __vmux_zdotdir
"#;

const ZSH_ZSHRC: &str = include_str!("shell_integration/zsh.sh");

const FISH_INIT: &str = include_str!("shell_integration/fish.fish");

const NU_HOOKS: &str = include_str!("shell_integration/nu.nu");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shell {
    Bash,
    Zsh,
    Fish,
    Nu,
}

impl TryFrom<&str> for Shell {
    type Error = ();

    fn try_from(command: &str) -> Result<Self, Self::Error> {
        let base = Path::new(command)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(())?;
        match base {
            "bash" => Ok(Self::Bash),
            "zsh" => Ok(Self::Zsh),
            "fish" => Ok(Self::Fish),
            "nu" | "nushell" => Ok(Self::Nu),
            _ => Err(()),
        }
    }
}

#[cfg(test)]
impl Shell {
    pub(crate) fn detect(command: &str) -> Option<Self> {
        Self::try_from(command).ok()
    }
}

pub(crate) struct ShellIntegration<'a>(pub(crate) &'a Path);

impl<'a>
    From<(
        ShellIntegration<'a>,
        &str,
        &mut Vec<String>,
        &mut Vec<(String, String)>,
    )> for ShellIntegration<'a>
{
    fn from(
        (integration, command, args, env): (
            ShellIntegration<'a>,
            &str,
            &mut Vec<String>,
            &mut Vec<(String, String)>,
        ),
    ) -> Self {
        if args.iter().any(|argument| argument == "-c") {
            return integration;
        }
        let Ok(shell) = Shell::try_from(command) else {
            return integration;
        };
        let _ = CreatedDirectory::try_from(integration.0);
        let write_atomic = |path: &Path, content: &[u8]| -> io::Result<()> {
            if Option::<Vec<u8>>::try_from(BoundedRegular(path, content.len() as u64))
                .ok()
                .flatten()
                .is_some_and(|existing| existing == content)
            {
                return Ok(());
            }
            AtomicPublication::from((path, content)).result
        };
        let prepend_args = |args: &mut Vec<String>, mut head: Vec<String>| {
            head.append(args);
            *args = head;
        };
        match shell {
            Shell::Bash => {
                let rc = integration.0.join("bashrc");
                if write_atomic(&rc, BASH_RC.as_bytes()).is_ok() {
                    prepend_args(
                        args,
                        vec!["--rcfile".to_string(), rc.to_string_lossy().into_owned()],
                    );
                }
            }
            Shell::Zsh => {
                let zdir = integration.0.join("zsh");
                if CreatedDirectory::try_from(zdir.as_path()).is_ok()
                    && write_atomic(&zdir.join(".zshenv"), ZSH_ZSHENV.as_bytes()).is_ok()
                    && write_atomic(&zdir.join(".zprofile"), ZSH_ZPROFILE.as_bytes()).is_ok()
                    && write_atomic(&zdir.join(".zshrc"), ZSH_ZSHRC.as_bytes()).is_ok()
                {
                    let isolated =
                        vmux_profile::PathsIsolated::from(&vmux_profile::Paths::from(())).0;
                    let orig = env
                        .iter()
                        .find(|(key, _)| key == "ZDOTDIR")
                        .or_else(|| env.iter().find(|(key, _)| key == "HOME"))
                        .map(|(_, value)| value.clone())
                        .or_else(|| {
                            if isolated {
                                return None;
                            }
                            let process_env = ProcessEnvConfig::from(CurrentProcessEnv);
                            process_env.zdotdir.or_else(|| {
                                process_env
                                    .home
                                    .map(|home| home.to_string_lossy().into_owned())
                            })
                        })
                        .unwrap_or_default();
                    for (key, value) in [
                        ("__VMUX_ZDOTDIR_ORIG", orig),
                        ("ZDOTDIR", zdir.to_string_lossy().into_owned()),
                    ] {
                        if let Some(entry) = env.iter_mut().find(|(current, _)| current == key) {
                            entry.1 = value;
                        } else {
                            env.push((key.to_string(), value));
                        }
                    }
                }
            }
            Shell::Fish => {
                prepend_args(
                    args,
                    vec!["--init-command".to_string(), FISH_INIT.to_string()],
                );
            }
            Shell::Nu => {
                let config = integration.0.join("config.nu");
                if write_atomic(&config, NuConfig::from(env.as_slice()).0.as_bytes()).is_ok() {
                    prepend_args(
                        args,
                        vec![
                            "--config".to_string(),
                            config.to_string_lossy().into_owned(),
                        ],
                    );
                }
            }
        }
        integration
    }
}

struct NuConfig(String);

impl From<&[(String, String)]> for NuConfig {
    fn from(env: &[(String, String)]) -> Self {
        let isolated = vmux_profile::PathsIsolated::from(&vmux_profile::Paths::from(())).0;
        let process_env = (!isolated).then(|| ProcessEnvConfig::from(CurrentProcessEnv));
        let lookup = |name: &str, fallback: Option<&Path>| {
            env.iter()
                .rev()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .or_else(|| fallback.map(Path::to_path_buf))
        };
        let dir = lookup(
            "NU_CONFIG_DIR",
            process_env
                .as_ref()
                .and_then(|env| env.nu_config_dir.as_deref()),
        )
        .or_else(|| {
            lookup(
                "XDG_CONFIG_HOME",
                process_env
                    .as_ref()
                    .and_then(|env| env.xdg_config_home.as_deref()),
            )
            .map(|xdg| xdg.join("nushell"))
        })
        .or_else(|| {
            lookup(
                "HOME",
                process_env.as_ref().and_then(|env| env.home.as_deref()),
            )
            .map(|home| NuDefaultConfigBase::from(home.as_path()).0.join("nushell"))
        });
        let Some(path) = dir
            .map(|dir| dir.join("config.nu"))
            .filter(|path| ExistingPath::from(path.as_path()).0)
        else {
            return Self(NU_HOOKS.to_string());
        };
        let escaped = path
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        Self(format!("source \"{escaped}\"\n{NU_HOOKS}"))
    }
}

pub(crate) struct ShellDirectory<'a>(pub(crate) &'a str, pub(crate) &'a Path);

impl TryFrom<ShellDirectory<'_>> for String {
    type Error = ProcessRuntimeError;

    fn try_from(ShellDirectory(shell, path): ShellDirectory<'_>) -> Result<Self, Self::Error> {
        let path = path.to_str().ok_or_else(|| {
            ProcessRuntimeError::InvalidDirectoryPath("directory path is not UTF-8".to_string())
        })?;
        if path.chars().any(char::is_control) {
            return Err(ProcessRuntimeError::InvalidDirectoryPath(
                "directory path contains control characters".to_string(),
            ));
        }
        match Shell::try_from(shell).ok() {
            Some(Shell::Nu) => {
                let path = path.replace('\\', "\\\\").replace('"', "\\\"");
                Ok(format!("cd \"{path}\"\r"))
            }
            Some(Shell::Fish) => {
                let path = path.replace('\\', "\\\\").replace('\'', "\\'");
                Ok(format!("cd -- '{path}'\r"))
            }
            Some(Shell::Bash | Shell::Zsh) => {
                let path = path.replace('\'', "'\\''");
                Ok(format!("cd -- '{path}'\r"))
            }
            None => Err(ProcessRuntimeError::UnsupportedShell),
        }
    }
}

#[derive(Default)]
pub(crate) struct ShellInput {
    revision: u64,
    submitted: VecDeque<u64>,
    executing: Option<u64>,
    interrupted: Option<u64>,
    prompt_observed: bool,
    pub(crate) ready: bool,
    overflowed: bool,
    last_was_cr: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct ShellInputApplied;

impl From<(&mut ShellInput, &[u8])> for ShellInputApplied {
    fn from((input, bytes): (&mut ShellInput, &[u8])) -> Self {
        if bytes.is_empty() || bytes.iter().all(|byte| *byte == 0x0c) {
            return Self;
        }
        input.revision = input.revision.wrapping_add(1).max(1);
        input.ready = false;
        if bytes == b"\x03" {
            let confirmed = input.overflowed
                || input.executing.is_some()
                || (input.prompt_observed && input.submitted.is_empty());
            input.interrupted = confirmed.then_some(input.revision);
            if input.overflowed {
                input.submitted.clear();
                input.overflowed = false;
            }
        }
        for &byte in bytes {
            if byte == b'\n' && input.last_was_cr {
                input.last_was_cr = false;
                continue;
            }
            input.last_was_cr = byte == b'\r';
            if !matches!(byte, b'\r' | b'\n') {
                continue;
            }
            if input.submitted.len() == 256 {
                input.overflowed = true;
                return Self;
            }
            input.submitted.push_back(input.revision);
        }
        Self
    }
}

impl From<(&mut ShellInput, bool)> for ShellInputApplied {
    fn from((input, started): (&mut ShellInput, bool)) -> Self {
        if started {
            input.ready = false;
            input.executing = input.submitted.pop_front();
        } else {
            input.prompt_observed = true;
            let revision = input
                .executing
                .take()
                .or_else(|| input.submitted.pop_front())
                .unwrap_or(0);
            let interrupted = input.interrupted.take() == Some(input.revision);
            input.ready = !input.overflowed
                && input.submitted.is_empty()
                && (revision == input.revision || interrupted);
        }
        Self
    }
}

#[cfg(test)]
mod tests;
