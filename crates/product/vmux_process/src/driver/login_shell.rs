use std::io::Read;
use std::path::Path;
use std::process::Command;
#[cfg(not(unix))]
use std::process::Stdio;
#[cfg(not(unix))]
use std::sync::mpsc;
use std::time::Duration;

use portable_pty::{CommandBuilder, NativePtySystem, PtySize, PtySystem};
#[cfg(unix)]
use vmux_job::process::{BoundedProcess, BoundedProcessOptions, ProcessGroup};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_MAX_BYTES: usize = 1024 * 1024;

pub(crate) struct LoginShellDriver;

impl LoginShellDriver {
    pub(crate) fn isolated(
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
    pub(crate) fn capture_via_pty(shell: &str, args: &[String]) -> Option<Vec<u8>> {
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
        command.args(args);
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
        Some(bytes)
    }

    #[cfg(not(unix))]
    pub(crate) fn capture_via_pty(shell: &str, args: &[String]) -> Option<Vec<u8>> {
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
        cmd.args(args);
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
                let mut reader = reader.take(CAPTURE_MAX_BYTES as u64 + 1);
                let mut buf = Vec::new();
                let _ = reader.read_to_end(&mut buf);
                let _ = tx.send(buf);
            })
            .is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            drop(pair.master);
            return None;
        }
        let deadline = std::time::Instant::now() + CAPTURE_TIMEOUT;
        let mut exited = false;
        while std::time::Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        drop(pair.master);
        if !exited {
            return None;
        }
        let remaining = deadline
            .checked_duration_since(std::time::Instant::now())
            .unwrap_or(Duration::from_millis(200))
            .max(Duration::from_millis(200));
        let bytes = rx.recv_timeout(remaining).ok()?;
        if bytes.len() > CAPTURE_MAX_BYTES {
            return None;
        }
        Some(bytes)
    }

    #[cfg(unix)]
    pub(crate) fn nu_config_paths(shell: &str) -> Option<(String, String)> {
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
    pub(crate) fn nu_config_paths(shell: &str) -> Option<(String, String)> {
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
}
