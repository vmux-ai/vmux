use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::process::Command;
#[cfg(not(unix))]
use std::process::Stdio;
#[cfg(not(unix))]
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::Duration;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
#[cfg(unix)]
use vmux_spawn::{BoundedProcess, BoundedProcessOptions, ProcessGroup};

const ENV_BEGIN: &str = "__VMUX_LOGIN_ENV_BEGIN_7Qz9__";
const ENV_END: &str = "__VMUX_LOGIN_ENV_END_7Qz9__";

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_MAX_BYTES: usize = 1024 * 1024;

static CACHE: EnvironmentCache = EnvironmentCache::new();

struct EnvironmentCache {
    values: OnceLock<Vec<(String, String)>>,
    capture: Mutex<()>,
}

impl EnvironmentCache {
    const fn new() -> Self {
        Self {
            values: OnceLock::new(),
            capture: Mutex::new(()),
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
        let Some(values) = LoginShellEnvironment::capture_snapshot(shell) else {
            return &[];
        };
        if vmux_job::BlockingCancellation::canceled() {
            return &[];
        }
        let _ = self.values.set(values);
        self.values.get().map(Vec::as_slice).unwrap_or(&[])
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
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolated() {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            command.env_clear().envs(Self::get(&shell).iter().cloned());
        }
    }

    pub fn protect_isolated_configuration(command: &mut Command) {
        let paths = vmux_profile::ProfilePaths::current();
        if !paths.isolated() {
            return;
        }
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
        Self::protect_configuration(command, Self::get(&shell));
    }

    fn protect_configuration(command: &mut Command, environment: &[(String, String)]) {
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
            }
        }
    }

    pub fn apply_pty_isolation(command: &mut CommandBuilder) {
        if vmux_profile::ProfilePaths::current().isolated() {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into());
            Self::isolate_pty(command, Self::get(&shell));
        }
    }

    fn isolate_pty(command: &mut CommandBuilder, environment: &[(String, String)]) {
        command.env_clear();
        for (key, value) in environment {
            command.env(key, value);
        }
    }

    fn capture_snapshot(shell: &str) -> Option<Vec<(String, String)>> {
        let paths = vmux_profile::ProfilePaths::current();
        if paths.isolated() {
            return Some(Self::isolated(&paths.tool_home(), std::env::vars()));
        }
        Self::capture_via_pty(shell)
    }

    #[cfg(test)]
    fn capture(shell: &str) -> Vec<(String, String)> {
        Self::capture_snapshot(shell).unwrap_or_default()
    }

    fn isolated(
        home: &Path,
        inherited: impl IntoIterator<Item = (String, String)>,
    ) -> Vec<(String, String)> {
        let keys = std::env::var("VMUX_TEST_ENV_KEYS").ok().as_deref() == Some("1");
        let mut environment = Vec::new();
        let mut original_home = None;
        let mut rustup_home = None;
        for (key, value) in inherited {
            if key == "HOME" {
                original_home = Some(std::path::PathBuf::from(value));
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
        environment.push((
            "CARGO_HOME".into(),
            home.join(".cargo").to_string_lossy().into_owned(),
        ));
        environment.push(("HOME".into(), home.to_string_lossy().into_owned()));
        environment.push((
            "VIBE_HOME".into(),
            home.join(".vibe").to_string_lossy().into_owned(),
        ));
        environment.push(("VIBE_TEST_DISABLE_KEYRING".into(), "1".into()));
        environment.push((
            "CODEX_HOME".into(),
            home.join(".codex").to_string_lossy().into_owned(),
        ));
        for key in ["CLAUDE_CONFIG_DIR", "CLAUDE_SECURESTORAGE_CONFIG_DIR"] {
            environment.push((
                key.into(),
                home.join(".claude").to_string_lossy().into_owned(),
            ));
        }
        environment.push((
            "XDG_CONFIG_HOME".into(),
            home.join(".config").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_CACHE_HOME".into(),
            home.join(".cache").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_DATA_HOME".into(),
            home.join(".local/share").to_string_lossy().into_owned(),
        ));
        environment.push((
            "XDG_STATE_HOME".into(),
            home.join(".local/state").to_string_lossy().into_owned(),
        ));
        environment
    }

    #[cfg(unix)]
    fn capture_via_pty(shell: &str) -> Option<Vec<(String, String)>> {
        let args = Self::capture_args(shell);
        if vmux_job::BlockingCancellation::canceled() {
            return None;
        }
        let pair = NativePtySystem::default()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .ok()?;
        let descriptor = pair.master.as_raw_fd()?;
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
        {
            return None;
        }
        let mut reader = pair.master.try_clone_reader().ok()?;
        let mut command = CommandBuilder::new(shell);
        command.args(&args);
        for (key, value) in std::env::vars() {
            command.env(key, value);
        }
        command.env("TERM", "xterm-256color");
        if let Some(home) = std::env::var_os("HOME") {
            command.cwd(home);
        }
        let mut child = pair.slave.spawn_command(command).ok()?;
        drop(pair.slave);
        let deadline = std::time::Instant::now() + CAPTURE_TIMEOUT;
        let mut bytes = Vec::new();
        let mut buffer = [0; 8192];
        let mut accepted = true;
        loop {
            if vmux_job::BlockingCancellation::canceled() || std::time::Instant::now() >= deadline {
                accepted = false;
                break;
            }
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if bytes.len().saturating_add(count) > CAPTURE_MAX_BYTES {
                        accepted = false;
                        break;
                    }
                    bytes.extend_from_slice(&buffer[..count]);
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(_) => {
                    accepted = false;
                    break;
                }
            }
        }
        while accepted && child.try_wait().ok().flatten().is_none() {
            if vmux_job::BlockingCancellation::canceled() || std::time::Instant::now() >= deadline {
                accepted = false;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if !accepted {
            drop(reader);
            drop(pair.master);
            if let Some(id) = child.process_id() {
                ProcessGroup::kill_pid(id);
            }
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        let _ = child.wait();
        drop(reader);
        drop(pair.master);
        Some(Self::extract(&bytes))
    }

    #[cfg(not(unix))]
    fn capture_via_pty(shell: &str) -> Option<Vec<(String, String)>> {
        let args = Self::capture_args(shell);

        let pty_system = NativePtySystem::default();
        let pair = pty_system
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .ok()?;

        let reader = pair.master.try_clone_reader().ok()?;

        let mut cmd = CommandBuilder::new(shell);
        cmd.args(&args);
        for (key, value) in std::env::vars() {
            cmd.env(key, value);
        }
        cmd.env("TERM", "xterm-256color");
        if let Some(home) = std::env::var_os("HOME") {
            cmd.cwd(home);
        }

        let mut child = pair.slave.spawn_command(cmd).ok()?;
        drop(pair.slave);

        let (tx, rx) = mpsc::channel();
        if std::thread::Builder::new()
            .name("login-shell-env-capture".to_string())
            .spawn(move || {
                let mut reader = reader;
                let mut buf = Vec::new();
                let _ = reader.read_to_end(&mut buf);
                let _ = tx.send(buf);
            })
            .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }

        let bytes = match rx.recv_timeout(CAPTURE_TIMEOUT) {
            Ok(buf) => buf,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        };
        let _ = child.wait();

        Some(Self::extract(&bytes))
    }

    fn capture_args(shell: &str) -> Vec<String> {
        let base = Path::new(shell)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(shell);
        match base {
            "nu" | "nushell" => {
                let command = format!("print '{ENV_BEGIN}'; /usr/bin/env; print '{ENV_END}'");
                match Self::nu_config_paths(shell) {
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

    #[cfg(unix)]
    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        let mut command = Command::new(shell);
        command.args(["-c", "[$nu.env-path $nu.config-path] | to text"]);
        let options = BoundedProcessOptions::new(CAPTURE_TIMEOUT, 16 * 1024)
            .with_grace(Duration::ZERO)
            .with_capture_stderr(false)
            .with_kill_group_on_exit(false);
        let output =
            BoundedProcess::run(command, options, vmux_job::BlockingCancellation::canceled).ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Some((lines.next()?.to_string(), lines.next()?.to_string()))
    }

    #[cfg(not(unix))]
    fn nu_config_paths(shell: &str) -> Option<(String, String)> {
        let output = Command::new(shell)
            .args(["-c", "[$nu.env-path $nu.config-path] | to text"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let env_path = lines.next()?.to_string();
        let config_path = lines.next()?.to_string();
        Some((env_path, config_path))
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
