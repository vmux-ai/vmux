use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use crate::core::repository::GitError;

use super::fs::GitFsIo;

pub(crate) struct GitCommand;

struct GitOutputCapture {
    bytes: Vec<u8>,
}

struct GitChild {
    child: Child,
    reaped: bool,
    poll_delay: Duration,
}

impl GitChild {
    fn new(child: Child) -> Self {
        Self {
            child,
            reaped: false,
            poll_delay: Duration::from_millis(2),
        }
    }

    fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        let status = self.child.try_wait()?;
        self.reaped |= status.is_some();
        Ok(status)
    }

    fn pause(&mut self, deadline: Instant) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        std::thread::sleep(remaining.min(self.poll_delay));
        self.poll_delay = self.poll_delay.saturating_mul(2).min(GitCommand::POLL);
    }

    fn stop(&mut self) -> std::io::Result<ExitStatus> {
        if let Some(status) = self.try_wait()? {
            return Ok(status);
        }
        self.signal(libc::SIGTERM);
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.signal(libc::SIGKILL);
        let _ = self.child.kill();
        let status = self.child.wait()?;
        self.reaped = true;
        Ok(status)
    }

    fn abort_group(&mut self) {
        self.signal(libc::SIGTERM);
        std::thread::sleep(Duration::from_millis(50));
        self.signal(libc::SIGKILL);
        if !self.reaped {
            let _ = self.child.kill();
            let _ = self.child.wait();
            self.reaped = true;
        }
    }

    #[cfg(unix)]
    fn signal(&self, signal: libc::c_int) {
        unsafe {
            libc::kill(-(self.child.id() as i32), signal);
        }
    }

    #[cfg(not(unix))]
    fn signal(&self, _signal: libc::c_int) {}
}

impl Drop for GitChild {
    fn drop(&mut self) {
        if !self.reaped {
            self.abort_group();
        }
    }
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
            Self::output_raw(&mut command, None, GitCommand::TIMEOUT)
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
                    GitCommand::FALLBACK_LOCAL_ENV_VARS
                        .iter()
                        .map(|s| s.to_string())
                        .collect()
                })
        })
    }

    pub(crate) fn command(root: &Path) -> Command {
        let mut command = Command::new("git");
        command.current_dir(root).env("GIT_TERMINAL_PROMPT", "0");
        for variable in Self::local_env_vars() {
            command.env_remove(variable);
        }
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
        let output = Self::output_raw(&mut command, None, timeout)?;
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
        Self::output_raw(&mut command, Some(input), GitCommand::TIMEOUT)
    }

    pub(crate) fn output(command: &mut Command) -> Result<Output, GitError> {
        Self::output_raw(command, None, GitCommand::TIMEOUT)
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
        let mut child = GitChild::new(GitFsIo::clone_and_spawn(command, file)?);
        let stderr = child
            .child
            .stderr
            .take()
            .ok_or_else(|| GitError("git stderr unavailable".to_string()))?;
        let used = Arc::new(AtomicUsize::new(0));
        let overflow = Arc::new(AtomicBool::new(false));
        let (stderr_tx, stderr_rx) = mpsc::sync_channel(1);
        let stderr_overflow = Arc::clone(&overflow);
        if let Err(error) = std::thread::Builder::new()
            .name("vmux-git-stderr".to_string())
            .spawn(move || {
                let _ = stderr_tx.send(GitOutputCapture::read(stderr, used, stderr_overflow));
            })
        {
            return Err(GitError(format!("failed to read git stderr: {error}")));
        }
        let deadline = Instant::now() + GitCommand::TIMEOUT;
        let mut interrupted = None;
        let status = loop {
            if overflow.load(Ordering::Acquire) {
                interrupted = Some("git command output exceeded 32 MiB");
                break child
                    .stop()
                    .map_err(|error| GitError(format!("failed to wait for git: {error}")))?;
            }
            if vmux_job::blocking::BlockingCancellation::canceled() {
                interrupted = Some("git command canceled");
                break child
                    .stop()
                    .map_err(|error| GitError(format!("failed to wait for git: {error}")))?;
            }
            let now = Instant::now();
            if now >= deadline {
                interrupted = Some("git command timed out");
                break child
                    .stop()
                    .map_err(|error| GitError(format!("failed to wait for git: {error}")))?;
            }
            if let Some(status) = child
                .try_wait()
                .map_err(|error| GitError(format!("failed to wait for git: {error}")))?
            {
                break status;
            }
            child.pause(deadline);
        };
        let stderr = Self::receive(
            stderr_rx,
            Instant::now() + GitCommand::IO_DRAIN_TIMEOUT,
            "git stderr",
        )?
        .map_err(|error| GitError(format!("failed to read git stderr: {error}")))?;
        if let Some(message) = interrupted {
            return Err(GitError(message.to_string()));
        }
        if !status.success() {
            return Err(Self::error("", &String::from_utf8_lossy(&stderr.bytes)));
        }
        Ok(())
    }

    fn spawn_pipe_reader<R: Read + Send + 'static>(
        name: &str,
        stream: &str,
        reader: R,
        used: &Arc<AtomicUsize>,
        overflow: &Arc<AtomicBool>,
    ) -> Result<mpsc::Receiver<std::io::Result<GitOutputCapture>>, GitError> {
        let (tx, rx) = mpsc::sync_channel(1);
        let used = Arc::clone(used);
        let overflow = Arc::clone(overflow);
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || {
                let _ = tx.send(GitOutputCapture::read(reader, used, overflow));
            })
            .map_err(|error| GitError(format!("failed to read {stream}: {error}")))?;
        Ok(rx)
    }

    fn wait_for_child(
        child: &mut GitChild,
        overflow: &AtomicBool,
        deadline: Instant,
    ) -> Result<(ExitStatus, Option<&'static str>), GitError> {
        loop {
            let reason = if overflow.load(Ordering::Acquire) {
                Some("git command output exceeded 32 MiB")
            } else if vmux_job::blocking::BlockingCancellation::canceled() {
                Some("git command canceled")
            } else if Instant::now() >= deadline {
                Some("git command timed out")
            } else {
                None
            };
            if let Some(reason) = reason {
                let status = child
                    .stop()
                    .map_err(|error| GitError(format!("failed to wait for git: {error}")))?;
                return Ok((status, Some(reason)));
            }
            if let Some(status) = child
                .try_wait()
                .map_err(|error| GitError(format!("failed to wait for git: {error}")))?
            {
                return Ok((status, None));
            }
            child.pause(deadline);
        }
    }

    fn receive_or_abort<T>(
        child: &mut GitChild,
        result: Result<std::io::Result<T>, GitError>,
        error_prefix: &str,
    ) -> Result<T, GitError> {
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                child.abort_group();
                return Err(error);
            }
        };
        result.map_err(|error| GitError(format!("{error_prefix}: {error}")))
    }

    fn output_raw(
        command: &mut Command,
        input: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<Output, GitError> {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(GitError("git command canceled".to_string()));
        }
        command
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            command.process_group(0);
        }
        let mut child = GitChild::new(
            command
                .spawn()
                .map_err(|error| GitError(format!("failed to run git: {error}")))?,
        );
        let stdout = child
            .child
            .stdout
            .take()
            .ok_or_else(|| GitError("git stdout unavailable".to_string()))?;
        let stderr = child
            .child
            .stderr
            .take()
            .ok_or_else(|| GitError("git stderr unavailable".to_string()))?;
        let stdin = child.child.stdin.take();
        let used = Arc::new(AtomicUsize::new(0));
        let overflow = Arc::new(AtomicBool::new(false));
        let stdout_rx =
            Self::spawn_pipe_reader("vmux-git-stdout", "git stdout", stdout, &used, &overflow)?;
        let stderr_rx =
            Self::spawn_pipe_reader("vmux-git-stderr", "git stderr", stderr, &used, &overflow)?;
        let writer = match (stdin, input) {
            (Some(mut stdin), Some(input)) => {
                let input = input.to_vec();
                let (tx, rx) = mpsc::sync_channel(1);
                std::thread::Builder::new()
                    .name("vmux-git-stdin".to_string())
                    .spawn(move || {
                        let _ = tx.send(stdin.write_all(&input));
                    })
                    .map_err(|error| GitError(format!("failed to write git stdin: {error}")))?;
                Some(rx)
            }
            _ => None,
        };
        let (status, interrupted) =
            Self::wait_for_child(&mut child, &overflow, Instant::now() + timeout)?;
        let drain_deadline = Instant::now() + GitCommand::IO_DRAIN_TIMEOUT;
        let write = writer.map(|writer| Self::receive(writer, drain_deadline, "git stdin"));
        let stdout = Self::receive(stdout_rx, drain_deadline, "git stdout");
        let stderr = Self::receive(stderr_rx, drain_deadline, "git stderr");
        if let Some(message) = interrupted {
            return Err(GitError(message.to_string()));
        }
        if let Some(write) = write {
            Self::receive_or_abort(&mut child, write, "failed to write git stdin")?;
        }
        let stdout = Self::receive_or_abort(&mut child, stdout, "failed to read git stdout")?;
        let stderr = Self::receive_or_abort(&mut child, stderr, "failed to read git stderr")?;
        Ok(Output {
            status,
            stdout: stdout.bytes,
            stderr: stderr.bytes,
        })
    }

    fn receive<T>(
        receiver: mpsc::Receiver<T>,
        deadline: Instant,
        stream: &str,
    ) -> Result<T, GitError> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        receiver
            .recv_timeout(remaining)
            .map_err(|_| GitError(format!("{stream} did not close")))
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
    const FALLBACK_LOCAL_ENV_VARS: &'static [&'static str] = &[
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_CONFIG",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_DIR",
        "GIT_GRAFT_FILE",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_OBJECT_DIRECTORY",
        "GIT_PREFIX",
        "GIT_REPLACE_REF_BASE",
        "GIT_SHALLOW_FILE",
        "GIT_WORK_TREE",
    ];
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
