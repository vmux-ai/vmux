use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock, TryLockError};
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
        for (key, value) in std::env::vars_os() {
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

static CACHE: EnvironmentCache = EnvironmentCache::new();

struct EnvironmentCache {
    values: OnceLock<Vec<(String, String)>>,
    capture: Mutex<()>,
    allow_isolation: bool,
}

impl EnvironmentCache {
    const fn new() -> Self {
        Self {
            values: OnceLock::new(),
            capture: Mutex::new(()),
            allow_isolation: true,
        }
    }

    #[cfg(test)]
    const fn native() -> Self {
        Self {
            values: OnceLock::new(),
            capture: Mutex::new(()),
            allow_isolation: false,
        }
    }

    fn get(&self, shell: &str, cancel: &CancelToken) -> &[(String, String)] {
        if let Some(values) = self.values.get() {
            return values;
        }
        let _capture = loop {
            if cancel.is_canceled() {
                return &[];
            }
            match self.capture.try_lock() {
                Ok(guard) => break guard,
                Err(TryLockError::Poisoned(error)) => break error.into_inner(),
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        if let Some(values) = self.values.get() {
            return values;
        }
        let Some(values) = (if self.allow_isolation {
            Self::capture_snapshot(shell, cancel)
        } else {
            let args = Self::capture_args(shell, cancel);
            CapturedPtyOutput::from((shell, args.as_slice(), cancel))
                .0
                .map(|bytes| CapturedEnvironment(&bytes).extract())
        }) else {
            return &[];
        };
        if cancel.is_canceled() {
            return &[];
        }
        let _ = self.values.set(values);
        self.values.get().map(Vec::as_slice).unwrap_or(&[])
    }

    fn capture_snapshot(shell: &str, cancel: &CancelToken) -> Option<Vec<(String, String)>> {
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolates_agent_home() {
            let env = ProcessEnvConfig::from(CurrentProcessEnv);
            return Some(IsolatedEnvironment(&paths.tool_home()).build(env.vars));
        }
        let args = Self::capture_args(shell, cancel);
        CapturedPtyOutput::from((shell, args.as_slice(), cancel))
            .0
            .map(|bytes| CapturedEnvironment(&bytes).extract())
    }

    fn capture_args(shell: &str, cancel: &CancelToken) -> Vec<String> {
        let base = Path::new(shell)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(shell);
        match base {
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
        }
    }
}

struct IsolatedCommand<'a>(&'a mut Command);

impl IsolatedCommand<'_> {
    fn protect(&mut self, environment: &[(String, String)]) {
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
                self.0.env(key, value);
            }
        }
    }
}

struct IsolatedPty<'a>(&'a mut CommandBuilder);

impl IsolatedPty<'_> {
    fn apply(&mut self, environment: &[(String, String)]) {
        self.0.env_clear();
        for (key, value) in environment {
            self.0.env(key, value);
        }
    }
}

struct IsolatedEnvironment<'a>(&'a Path);

impl IsolatedEnvironment<'_> {
    fn build(self, inherited: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
        let inherited: Vec<(String, String)> = inherited.into_iter().collect();
        let keys = inherited
            .iter()
            .rev()
            .find(|(key, _)| key == "VMUX_TEST_ENV_KEYS")
            .is_some_and(|(_, value)| value == "1");
        let mut environment = Vec::new();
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
        let home = self.0;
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

impl CapturedEnvironment<'_> {
    fn extract(&self) -> Vec<(String, String)> {
        let text = String::from_utf8_lossy(self.0);
        let mut started = false;
        let mut body = String::new();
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
            body.push_str(line);
            body.push('\n');
        }
        CapturedEnvironment(body.as_bytes()).parse()
    }

    fn parse(&self) -> Vec<(String, String)> {
        String::from_utf8_lossy(self.0)
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(key, _)| !key.is_empty())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LoginShellEnvironment {
    entries: &'static [(String, String)],
}

impl LoginShellEnvironment {
    pub fn load(shell: &str) -> Self {
        Self {
            entries: CACHE.get(shell, &CancelToken::none()),
        }
    }

    pub fn load_cancellable(shell: &str, cancel: &CancelToken) -> Self {
        Self {
            entries: CACHE.get(shell, cancel),
        }
    }

    fn current() -> Self {
        let shell = ProcessEnvConfig::from(CurrentProcessEnv)
            .shell
            .unwrap_or_else(|| "/bin/sh".into());
        Self::load(&shell)
    }

    pub fn get(shell: &str) -> &'static [(String, String)] {
        Self::load(shell).entries
    }

    pub fn get_cancellable(shell: &str, cancel: &CancelToken) -> &'static [(String, String)] {
        Self::load_cancellable(shell, cancel).entries
    }

    pub fn prewarm(shell: String) {
        if CACHE.values.get().is_some() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("login-shell-env-prewarm".to_string())
            .spawn(move || {
                Self::load(&shell);
            });
    }

    pub fn merge(env: &mut Vec<(String, String)>, shell: &str) {
        Self::load(shell).merge_into(env);
    }

    pub fn apply_isolation(command: &mut Command) {
        if vmux_profile::ProfilePaths::current().isolates_agent_home() {
            command
                .env_clear()
                .envs(Self::current().entries.iter().cloned());
        }
    }

    pub fn protect_isolated_configuration(command: &mut Command) {
        if !vmux_profile::ProfilePaths::current().isolates_agent_home() {
            return;
        }
        IsolatedCommand(command).protect(Self::current().entries);
    }

    pub fn apply_pty_isolation(command: &mut CommandBuilder) {
        if vmux_profile::ProfilePaths::current().isolated() {
            IsolatedPty(command).apply(Self::current().entries);
        }
    }

    fn merge_into(&self, env: &mut Vec<(String, String)>) {
        env.extend(self.entries.iter().cloned());
        Self::dedup(env);
    }

    #[cfg(test)]
    fn protect_configuration(command: &mut Command, environment: &[(String, String)]) {
        IsolatedCommand(command).protect(environment);
    }

    #[cfg(test)]
    fn isolate_pty(command: &mut CommandBuilder, environment: &[(String, String)]) {
        IsolatedPty(command).apply(environment);
    }

    #[cfg(test)]
    fn isolated(
        home: &Path,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Vec<(String, String)> {
        IsolatedEnvironment(home).build(inherited)
    }

    #[cfg(test)]
    fn capture(shell: &str) -> Vec<(String, String)> {
        EnvironmentCache::capture_snapshot(shell, &CancelToken::none()).unwrap_or_default()
    }

    #[cfg(test)]
    fn capture_via_pty(shell: &str, cancel: &CancelToken) -> Option<Vec<(String, String)>> {
        let args = EnvironmentCache::capture_args(shell, cancel);
        CapturedPtyOutput::from((shell, args.as_slice(), cancel))
            .0
            .map(|bytes| CapturedEnvironment(&bytes).extract())
    }

    #[cfg(test)]
    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        NuConfigPaths::from((shell, &CancelToken::none())).0
    }

    #[cfg(test)]
    fn extract(bytes: &[u8]) -> Vec<(String, String)> {
        CapturedEnvironment(bytes).extract()
    }

    #[cfg(test)]
    fn parse(bytes: &[u8]) -> Vec<(String, String)> {
        CapturedEnvironment(bytes).parse()
    }

    fn dedup(env: &mut Vec<(String, String)>) {
        let mut seen = HashSet::new();
        let mut deduped = Vec::with_capacity(env.len());
        for (key, value) in std::mem::take(env).into_iter().rev() {
            if seen.insert(key.clone()) {
                deduped.push((key, value));
            }
        }
        deduped.reverse();
        *env = deduped;
    }
}

#[cfg(test)]
mod tests;
