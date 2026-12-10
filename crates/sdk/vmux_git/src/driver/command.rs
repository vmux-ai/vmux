use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bevy_tasks::{IoTaskPool, TaskPool};
use vmux_job::process::{
    BoundedProcess, BoundedProcessOptions, OwnedProcessGroup, OwnedProcessGroupIo, ProcessError,
};

use crate::core::repository::GitError;

use super::fs::GitFsIo;

pub(crate) struct GitCommand;

struct GitOutputCapture {
    bytes: Vec<u8>,
}

impl GitOutputCapture {
    fn read(
        mut source: impl Read,
        used: Arc<AtomicUsize>,
        overflow: Arc<AtomicBool>,
    ) -> std::io::Result<Self> {
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 16 * 1024];
        loop {
            let read = source.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            let before = used.fetch_add(read, Ordering::AcqRel);
            let remaining = GitCommand::OUTPUT_LIMIT.saturating_sub(before);
            let kept = read.min(remaining);
            bytes.extend_from_slice(&chunk[..kept]);
            if kept != read {
                overflow.store(true, Ordering::Release);
                break;
            }
        }
        Ok(Self { bytes })
    }
}

impl GitCommand {
    pub(crate) fn local_env_vars() -> &'static [String] {
        static VARS: OnceLock<Vec<String>> = OnceLock::new();
        VARS.get_or_init(|| {
            let mut command = Command::new("git");
            command.args(["rev-parse", "--local-env-vars"]);
            Self::output_raw(command, None, GitCommand::TIMEOUT)
                .ok()
                .filter(|out| out.status.success())
                .map(|out| {
                    String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(str::trim)
                        .filter(|line| !line.is_empty())
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .filter(|vars| !vars.is_empty())
                .unwrap_or_else(|| {
                    vmux_job::process::GIT_ISOLATED_ENV_VARS
                        .iter()
                        .map(|variable| (*variable).to_string())
                        .collect()
                })
        })
    }

    pub(crate) fn command(root: &Path) -> Command {
        let mut command = Command::new("git");
        command.current_dir(root).args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.quotePath=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.fd.allow=never",
        ]);
        vmux_job::process::GitEnv.scrub(&mut command);
        for variable in Self::local_env_vars() {
            command.env_remove(variable);
        }
        command
    }

    pub(crate) fn literal(root: &Path) -> Command {
        let mut command = Self::command(root);
        command.env("GIT_LITERAL_PATHSPECS", "1");
        command
    }

    pub(crate) fn run(root: &Path, args: &[&str]) -> Result<(String, String, bool), GitError> {
        Self::run_with_timeout(root, args, GitCommand::TIMEOUT)
    }

    pub(crate) fn run_with_timeout(
        root: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<(String, String, bool), GitError> {
        let mut command = Self::command(root);
        command.args(args);
        let output = Self::output_raw(command, None, timeout)?;
        Ok((
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.success(),
        ))
    }

    pub(crate) fn read(root: &Path, args: &[&str]) -> Result<(String, String, bool), GitError> {
        let (stdout, stderr, ok) = Self::read_bytes(root, args)?;
        Ok((String::from_utf8_lossy(&stdout).into_owned(), stderr, ok))
    }

    pub(crate) fn read_bytes(
        root: &Path,
        args: &[&str],
    ) -> Result<(Vec<u8>, String, bool), GitError> {
        let mut command = Self::command(root);
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        let output = Self::output(&mut command)?;
        Ok((
            output.stdout,
            String::from_utf8_lossy(&output.stderr).into_owned(),
            output.status.success(),
        ))
    }

    pub(crate) fn output_with_input(
        root: &Path,
        args: &[&str],
        input: &[u8],
    ) -> Result<Output, GitError> {
        let mut command = Self::command(root);
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        Self::output_raw(command, Some(input), GitCommand::TIMEOUT)
    }

    pub(crate) fn output(command: &mut Command) -> Result<Output, GitError> {
        Self::output_raw_ref(command, None, GitCommand::TIMEOUT)
    }

    pub(crate) fn spool(command: &mut Command) -> Result<tempfile::NamedTempFile, GitError> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        Self::spool_into(command, file.as_file_mut())?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(file)
    }

    pub(crate) fn spool_into(
        command: &mut Command,
        file: &mut std::fs::File,
    ) -> Result<(), GitError> {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(GitError("git command canceled".to_string()));
        }
        let mut child = OwnedProcessGroup::from_child(GitFsIo::clone_and_spawn(command, file)?)
            .with_grace(Duration::from_millis(50));
        let stderr = OwnedProcessGroupIo::child_mut(&mut child)
            .stderr
            .take()
            .ok_or_else(|| GitError("git stderr unavailable".to_string()))?;
        let used = Arc::new(AtomicUsize::new(0));
        let overflow = Arc::new(AtomicBool::new(false));
        let stderr_overflow = Arc::clone(&overflow);
        let mut stderr_task = IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move { GitOutputCapture::read(stderr, used, stderr_overflow) });
        let deadline = Instant::now() + GitCommand::TIMEOUT;
        let mut poll_delay = Duration::from_millis(2);
        let mut interrupted = None;
        let status = loop {
            let file_overflow = file
                .metadata()
                .is_ok_and(|meta| meta.len() > GitCommand::OUTPUT_LIMIT as u64);
            let reason = if overflow.load(Ordering::Acquire) || file_overflow {
                Some("git command output exceeded 32 MiB")
            } else if vmux_job::blocking::BlockingCancellation::canceled() {
                Some("git command canceled")
            } else if Instant::now() >= deadline {
                Some("git command timed out")
            } else {
                None
            };
            if let Some(reason) = reason {
                interrupted = Some(reason);
                break OwnedProcessGroupIo::terminate_then_kill(
                    &mut child,
                    Duration::from_millis(500),
                )
                .map_err(|error| GitError(format!("failed to wait for git: {error}")))?;
            }
            if let Some(status) = OwnedProcessGroupIo::try_wait(&mut child)
                .map_err(|error| GitError(format!("failed to wait for git: {error}")))?
            {
                break status;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(remaining.min(poll_delay));
            poll_delay = poll_delay.saturating_mul(2).min(GitCommand::POLL);
        };
        let stderr = Self::receive_task(
            &mut stderr_task,
            Instant::now() + GitCommand::IO_DRAIN_TIMEOUT,
            "git stderr",
        )?
        .map_err(|error| GitError(format!("failed to read git stderr: {error}")))?;
        if let Some(message) = interrupted {
            return Err(GitError(message.to_string()));
        }
        if file
            .metadata()
            .is_ok_and(|meta| meta.len() > GitCommand::OUTPUT_LIMIT as u64)
        {
            return Err(GitError("git command output exceeded 32 MiB".to_string()));
        }
        if !status.success() {
            return Err(Self::error("", &String::from_utf8_lossy(&stderr.bytes)));
        }
        Ok(())
    }

    fn output_raw_ref(
        command: &mut Command,
        input: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Output, GitError> {
        let mut cloned = Command::new(command.get_program());
        cloned.args(command.get_args());
        if let Some(directory) = command.get_current_dir() {
            cloned.current_dir(directory);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => {
                    cloned.env(key, value);
                }
                None => {
                    cloned.env_remove(key);
                }
            }
        }
        Self::output_raw(cloned, input, timeout)
    }

    fn output_raw(
        command: Command,
        input: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Output, GitError> {
        let mut options = BoundedProcessOptions::new(timeout, GitCommand::OUTPUT_LIMIT)
            .with_combined_limit(true)
            .with_grace(Duration::from_millis(500))
            .with_drain_timeout(GitCommand::IO_DRAIN_TIMEOUT);
        if let Some(bytes) = input {
            options = options.with_stdin(bytes.to_vec());
        }
        BoundedProcess::run(
            command,
            options,
            vmux_job::blocking::BlockingCancellation::canceled,
        )
        .map(vmux_job::process::BoundedOutput::into_std_output)
        .map_err(|error| match error {
            ProcessError::Spawn(error) => GitError(format!("failed to run git: {error}")),
            ProcessError::Io(error) => GitError(format!("failed to read git output: {error}")),
            ProcessError::Canceled => GitError("git command canceled".to_string()),
            ProcessError::TimedOut => GitError("git command timed out".to_string()),
            ProcessError::OutputLimitExceeded(_) => {
                GitError("git command output exceeded 32 MiB".to_string())
            }
            ProcessError::PipesRemainedOpen => GitError("git output did not close".to_string()),
        })
    }

    fn receive_task<T>(
        task: &mut bevy_tasks::Task<T>,
        deadline: Instant,
        stream: &str,
    ) -> Result<T, GitError> {
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        loop {
            if let std::task::Poll::Ready(value) =
                std::future::Future::poll(std::pin::Pin::new(&mut *task), &mut context)
            {
                return Ok(value);
            }
            if Instant::now() >= deadline {
                return Err(GitError(format!("{stream} did not close")));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    pub(crate) fn error(stdout: &str, stderr: &str) -> GitError {
        let error = stderr.trim();
        GitError(if error.is_empty() {
            stdout.trim().to_string()
        } else {
            error.to_string()
        })
    }

    pub(crate) const MAX_DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
    const TIMEOUT: Duration = Duration::from_secs(120);
    pub(crate) const OPERATION_TIMEOUT: Duration = Duration::from_secs(900);
    const POLL: Duration = Duration::from_millis(50);
    const IO_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
    const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

    #[cfg(unix)]
    pub(crate) fn path_bytes(path: &Path) -> Vec<u8> {
        path.as_os_str().as_bytes().to_vec()
    }

    #[cfg(not(unix))]
    pub(crate) fn path_bytes(path: &Path) -> Vec<u8> {
        path.to_string_lossy().as_bytes().to_vec()
    }

    #[cfg(unix)]
    pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PathBuf::from(OsString::from_vec(bytes.to_vec()))
    }

    #[cfg(not(unix))]
    pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}
