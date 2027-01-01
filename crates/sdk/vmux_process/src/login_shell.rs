use std::collections::HashSet;
use std::env;
use std::mem;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::thread;
use std::time::Duration;

use portable_pty::CommandBuilder;
#[cfg(test)]
use portable_pty::{NativePtySystem, PtySize, PtySystem};
use vmux_job::CancelToken;

use crate::platform::{CapturedPtyOutput, NuConfigPaths};

const ENV_BEGIN: &str = "__VMUX_LOGIN_ENV_BEGIN_7Qz9__";
const ENV_END: &str = "__VMUX_LOGIN_ENV_END_7Qz9__";

#[derive(bevy_ecs::prelude::Resource, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProcessEnvConfig {
    pub(crate) vars: Vec<(String, String)>,
    pub(crate) shell: Option<String>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) zdotdir: Option<String>,
    pub(crate) nu_config_dir: Option<PathBuf>,
    pub(crate) xdg_config_home: Option<PathBuf>,
}

pub(crate) struct CurrentProcessEnv;

impl From<CurrentProcessEnv> for ProcessEnvConfig {
    fn from(_: CurrentProcessEnv) -> Self {
        let mut config = Self::default();
        for (key, value) in env::vars_os() {
            if let Some(name) = key.to_str() {
                match name {
                    "SHELL" => config.shell = value.to_str().map(str::to_string),
                    "HOME" if !value.is_empty() => config.home = Some(PathBuf::from(&value)),
                    "ZDOTDIR" => config.zdotdir = value.to_str().map(str::to_string),
                    "NU_CONFIG_DIR" if !value.is_empty() => {
                        config.nu_config_dir = Some(PathBuf::from(&value));
                    }
                    "XDG_CONFIG_HOME" if !value.is_empty() => {
                        config.xdg_config_home = Some(PathBuf::from(&value));
                    }
                    _ => {}
                }
            }
            if let (Ok(k), Ok(v)) = (key.into_string(), value.into_string()) {
                config.vars.push((k, v));
            }
        }
        config
    }
}

static CACHE: EnvironmentCache = EnvironmentCache {
    values: OnceLock::new(),
    capture: Mutex::new(()),
    allow_isolation: true,
};

struct EnvironmentCache {
    values: OnceLock<Vec<(String, String)>>,
    capture: Mutex<()>,
    allow_isolation: bool,
}

impl From<(&'static EnvironmentCache, &str, &CancelToken)> for LoginShellEnvironment {
    fn from((cache, shell, cancel): (&'static EnvironmentCache, &str, &CancelToken)) -> Self {
        if let Some(values) = cache.values.get() {
            return Self { entries: values };
        }
        let _capture = loop {
            if bool::from(cancel) {
                return Self { entries: &[] };
            }
            match cache.capture.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(error)) => break error.into_inner(),
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(5)),
            }
        };
        if let Some(values) = cache.values.get() {
            return Self { entries: values };
        }
        let paths = vmux_profile::Paths::current();
        let values = if cache.allow_isolation && vmux_profile::AgentHomeIsolated::from(&paths).0 {
            let env = ProcessEnvConfig::from(CurrentProcessEnv);
            let tool_home = vmux_profile::ToolHome::from(&paths).0;
            Some(Vec::from(IsolatedEnvironment(&tool_home, env.vars)))
        } else {
            let base = Path::new(shell)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(shell);
            let args = match base {
                "nu" | "nushell" => {
                    let command = format!("print '{ENV_BEGIN}'; /usr/bin/env; print '{ENV_END}'");
                    match NuConfigPaths::from((shell, cancel)).0 {
                        Some((env_path, config_path)) => vec![
                            "--env-config".to_string(),
                            env_path,
                            "--config".to_string(),
                            config_path,
                            "-c".to_string(),
                            command,
                        ],
                        None => vec!["-l".to_string(), "-c".to_string(), command],
                    }
                }
                _ => {
                    let command = format!(
                        "printf '%s\\n' '{ENV_BEGIN}'; /usr/bin/env; printf '%s\\n' '{ENV_END}'"
                    );
                    vec![
                        "-l".to_string(),
                        "-i".to_string(),
                        "-c".to_string(),
                        command,
                    ]
                }
            };
            CapturedPtyOutput::from((shell, args.as_slice(), cancel))
                .0
                .map(|bytes| Vec::from(CapturedEnvironment(&bytes)))
        };
        let Some(values) = values else {
            return Self { entries: &[] };
        };
        if bool::from(cancel) {
            return Self { entries: &[] };
        }
        let _ = cache.values.set(values);
        Self {
            entries: cache.values.get().map(Vec::as_slice).unwrap_or(&[]),
        }
    }
}

struct IsolatedCommand<'a>(&'a mut Command, &'a [(String, String)]);

impl From<IsolatedCommand<'_>> for usize {
    fn from(IsolatedCommand(command, environment): IsolatedCommand<'_>) -> Self {
        let mut applied = 0;
        for (key, value) in environment {
            if matches!(
                key.as_str(),
                "HOME"
                    | "CARGO_HOME"
                    | "XDG_CONFIG_HOME"
                    | "XDG_CACHE_HOME"
                    | "XDG_DATA_HOME"
                    | "XDG_STATE_HOME"
                    | "CODEX_HOME"
                    | "CLAUDE_CONFIG_DIR"
                    | "CLAUDE_SECURESTORAGE_CONFIG_DIR"
                    | "VIBE_HOME"
                    | "VIBE_TEST_DISABLE_KEYRING"
            ) {
                command.env(key, value);
                applied += 1;
            }
        }
        applied
    }
}

pub(crate) struct IsolatedPty<'a>(
    pub(crate) &'a mut CommandBuilder,
    pub(crate) &'a [(String, String)],
);

impl From<IsolatedPty<'_>> for usize {
    fn from(IsolatedPty(pty, environment): IsolatedPty<'_>) -> Self {
        pty.env_clear();
        for (key, value) in environment {
            pty.env(key, value);
        }
        environment.len()
    }
}

struct IsolatedEnvironment<'a>(&'a Path, Vec<(String, String)>);

impl From<IsolatedEnvironment<'_>> for Vec<(String, String)> {
    fn from(IsolatedEnvironment(home, inherited): IsolatedEnvironment<'_>) -> Self {
        let keys = inherited
            .iter()
            .rev()
            .find(|(key, _)| key == "VMUX_TEST_ENV_KEYS")
            .is_some_and(|(_, value)| value == "1");
        let mut environment = Self::new();
        let mut original_home = None;
        let mut rustup_home = None;
        for (key, value) in inherited {
            if key == "HOME" {
                original_home = Some(PathBuf::from(value));
                continue;
            }
            if key == "RUSTUP_HOME" {
                rustup_home = Some(value);
                continue;
            }
            if matches!(
                key.as_str(),
                "PATH"
                    | "TMPDIR"
                    | "LANG"
                    | "LC_ALL"
                    | "LC_CTYPE"
                    | "SHELL"
                    | "VMUX_DATA_DIR"
                    | "VMUX_PROFILE"
                    | "VMUX_TEST"
                    | "VMUX_TEST_ENV_KEYS"
            ) || (keys
                && matches!(
                    key.as_str(),
                    "ANTHROPIC_API_KEY" | "OPENAI_API_KEY" | "MISTRAL_API_KEY"
                ))
            {
                environment.push((key, value));
            }
        }
        if let Some(rustup_home) = rustup_home {
            environment.push(("RUSTUP_HOME".into(), rustup_home));
        } else if let Some(original_home) = original_home {
            environment.push((
                "RUSTUP_HOME".into(),
                original_home.join(".rustup").to_string_lossy().into_owned(),
            ));
        }
        for (key, suffix) in [
            ("CARGO_HOME", ".cargo"),
            ("VIBE_HOME", ".vibe"),
            ("CODEX_HOME", ".codex"),
            ("CLAUDE_CONFIG_DIR", ".claude"),
            ("CLAUDE_SECURESTORAGE_CONFIG_DIR", ".claude"),
            ("XDG_CONFIG_HOME", ".config"),
            ("XDG_CACHE_HOME", ".cache"),
            ("XDG_DATA_HOME", ".local/share"),
            ("XDG_STATE_HOME", ".local/state"),
        ] {
            environment.push((key.into(), home.join(suffix).to_string_lossy().into_owned()));
        }
        environment.push(("HOME".into(), home.to_string_lossy().into_owned()));
        environment.push(("VIBE_TEST_DISABLE_KEYRING".into(), "1".into()));
        environment
    }
}

struct CapturedEnvironment<'a>(&'a [u8]);

impl From<CapturedEnvironment<'_>> for Vec<(String, String)> {
    fn from(captured: CapturedEnvironment<'_>) -> Self {
        let text = String::from_utf8_lossy(captured.0);
        let mut started = false;
        let mut entries = Self::new();
        for line in text.lines() {
            if !started {
                if line.contains(ENV_BEGIN) {
                    started = true;
                }
                continue;
            }
            if line.contains(ENV_END) {
                break;
            }
            if let Some((key, value)) = line.split_once('=')
                && !key.is_empty()
            {
                entries.push((key.to_string(), value.to_string()));
            }
        }
        entries
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LoginShellEnvironment {
    pub entries: &'static [(String, String)],
}

impl From<&str> for LoginShellEnvironment {
    fn from(shell: &str) -> Self {
        Self::from((&CACHE, shell, &CancelToken::default()))
    }
}

impl From<(&str, &CancelToken)> for LoginShellEnvironment {
    fn from((shell, cancel): (&str, &CancelToken)) -> Self {
        Self::from((&CACHE, shell, cancel))
    }
}

impl From<String> for LoginShellEnvironment {
    fn from(shell: String) -> Self {
        if let Some(entries) = CACHE.values.get() {
            return Self { entries };
        }
        let _ = thread::Builder::new()
            .name("login-shell-env-prewarm".to_string())
            .spawn(move || {
                let _ = Self::from(shell.as_str());
            });
        Self { entries: &[] }
    }
}

impl From<(&mut Vec<(String, String)>, &str)> for LoginShellEnvironment {
    fn from((env, shell): (&mut Vec<(String, String)>, &str)) -> Self {
        let resolved = Self::from(shell);
        env.extend(resolved.entries.iter().cloned());
        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(env.len());
        for (key, value) in mem::take(env).into_iter().rev() {
            if seen.insert(key.clone()) {
                deduped.push((key, value));
            }
        }
        deduped.reverse();
        *env = deduped;
        resolved
    }
}

impl From<&mut Command> for LoginShellEnvironment {
    fn from(command: &mut Command) -> Self {
        if vmux_profile::AgentHomeIsolated::from(&vmux_profile::Paths::current()).0 {
            let resolved = Self::default();
            command.env_clear().envs(resolved.entries.iter().cloned());
            return resolved;
        }
        Self { entries: &[] }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IsolatedConfiguration;

impl From<&mut Command> for IsolatedConfiguration {
    fn from(command: &mut Command) -> Self {
        if vmux_profile::AgentHomeIsolated::from(&vmux_profile::Paths::current()).0 {
            let _ = usize::from(IsolatedCommand(
                command,
                LoginShellEnvironment::default().entries,
            ));
        }
        Self
    }
}

impl Default for LoginShellEnvironment {
    fn default() -> Self {
        let shell = ProcessEnvConfig::from(CurrentProcessEnv)
            .shell
            .unwrap_or_else(|| "/bin/sh".into());
        Self::from(shell.as_str())
    }
}

#[cfg(test)]
impl LoginShellEnvironment {
    fn capture_via_pty(shell: &str, cancel: &CancelToken) -> Option<Vec<(String, String)>> {
        let cache: &'static EnvironmentCache = Box::leak(Box::new(EnvironmentCache {
            values: OnceLock::new(),
            capture: Mutex::new(()),
            allow_isolation: false,
        }));
        let _ = Self::from((cache, shell, cancel));
        cache.values.get().cloned()
    }

    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        NuConfigPaths::from((shell, &CancelToken::default())).0
    }
}

#[cfg(test)]
mod tests;
