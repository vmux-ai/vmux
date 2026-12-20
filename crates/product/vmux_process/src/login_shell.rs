use std::collections::HashSet;
use std::path::Path;
use std::process::Command;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::Duration;

use portable_pty::CommandBuilder;
#[cfg(test)]
use portable_pty::{NativePtySystem, PtySize, PtySystem};

use crate::driver::login_shell::LoginShellDriver;

const ENV_BEGIN: &str = "__VMUX_LOGIN_ENV_BEGIN_7Qz9__";
const ENV_END: &str = "__VMUX_LOGIN_ENV_END_7Qz9__";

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

    fn get(&self, shell: &str) -> &[(String, String)] {
        if let Some(values) = self.values.get() {
            return values;
        }
        let _capture = loop {
            if vmux_job::BlockingCancellation::canceled() {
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
            LoginShellEnvironment::capture_snapshot(shell)
        } else {
            let args = LoginShellEnvironment::capture_args(shell);
            LoginShellDriver::capture_via_pty(shell, &args)
                .map(|bytes| LoginShellEnvironment::extract(&bytes))
        }) else {
            return &[];
        };
        if vmux_job::BlockingCancellation::canceled() {
            return &[];
        }
        let _ = self.values.set(values);
        self.values.get().map(Vec::as_slice).unwrap_or(&[])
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

pub struct LoginShellEnvironment;

impl LoginShellEnvironment {
    pub fn get(shell: &str) -> &'static [(String, String)] {
        CACHE.get(shell)
    }

    pub fn prewarm(shell: String) {
        if CACHE.values.get().is_some() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("login-shell-env-prewarm".to_string())
            .spawn(move || {
                Self::get(&shell);
            });
    }

    pub fn merge(env: &mut Vec<(String, String)>, shell: &str) {
        env.extend(Self::get(shell).iter().cloned());
        Self::dedup(env);
    }

    pub fn apply_isolation(command: &mut Command) {
        if vmux_profile::ProfilePaths::current().isolates_agent_home() {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            command.env_clear().envs(Self::get(&shell).iter().cloned());
        }
    }

    pub fn protect_isolated_configuration(command: &mut Command) {
        if !vmux_profile::ProfilePaths::current().isolates_agent_home() {
            return;
        }
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        IsolatedCommand(command).protect(Self::get(&shell));
    }

    pub fn apply_pty_isolation(command: &mut CommandBuilder) {
        if vmux_profile::ProfilePaths::current().isolated() {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            IsolatedPty(command).apply(Self::get(&shell));
        }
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
        LoginShellDriver::isolated(home, inherited)
    }

    fn capture_snapshot(shell: &str) -> Option<Vec<(String, String)>> {
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolates_agent_home() {
            return Some(LoginShellDriver::isolated(
                &paths.tool_home(),
                std::env::vars(),
            ));
        }
        let args = Self::capture_args(shell);
        LoginShellDriver::capture_via_pty(shell, &args).map(|bytes| Self::extract(&bytes))
    }

    #[cfg(test)]
    fn capture(shell: &str) -> Vec<(String, String)> {
        Self::capture_snapshot(shell).unwrap_or_default()
    }

    #[cfg(test)]
    fn capture_via_pty(shell: &str) -> Option<Vec<(String, String)>> {
        let args = Self::capture_args(shell);
        LoginShellDriver::capture_via_pty(shell, &args).map(|bytes| Self::extract(&bytes))
    }

    #[cfg(test)]
    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        LoginShellDriver::nu_config_paths(shell)
    }

    fn capture_args(shell: &str) -> Vec<String> {
        let base = Path::new(shell)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(shell);
        match base {
            "nu" | "nushell" => {
                let command = format!("print '{ENV_BEGIN}'; /usr/bin/env; print '{ENV_END}'");
                match LoginShellDriver::nu_config_paths(shell) {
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

    fn extract(bytes: &[u8]) -> Vec<(String, String)> {
        let text = String::from_utf8_lossy(bytes);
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
        Self::parse(body.as_bytes())
    }

    fn parse(bytes: &[u8]) -> Vec<(String, String)> {
        String::from_utf8_lossy(bytes)
            .lines()
            .filter_map(|line| line.split_once('='))
            .filter(|(key, _)| !key.is_empty())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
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
