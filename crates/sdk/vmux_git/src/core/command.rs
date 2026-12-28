use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::Duration;

use vmux_job::blocking::CancelToken;
use vmux_job::process::{
    BoundedOutput, BoundedProcess, BoundedProcessOptions, GIT_ISOLATED_ENV_VARS, GitEnv,
    ProcessError,
};

use crate::core::repository::GitError;
use crate::platform::{
    AppendedDiffSpool, ConfiguredCommand, DiffSpoolAppend, GitExecutable, PlatformPath,
    PlatformPathBytes, PlatformQuery,
};

const DEFAULT_GIT_ARGS: [&str; 8] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.quotePath=false",
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
];

pub(crate) struct GitCommand(Command);

impl GitCommand {
    pub(crate) const MAX_DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
    pub(crate) const OPERATION_TIMEOUT: Duration = Duration::from_secs(900);

    pub(crate) fn command(root: &Path) -> Command {
        let mut command =
            crate::storage::LocalCommand::command(GitExecutable::from(PlatformQuery(())).0);
        let _ = ConfiguredCommand::from(&mut command);
        command.current_dir(root).args(DEFAULT_GIT_ARGS);
        GitEnv::scrub(&mut command);
        for variable in GitProcess::local_env_vars() {
            command.env_remove(variable);
        }
        Self(command).0
    }

    pub(crate) fn literal(root: &Path) -> Command {
        let mut command = Self::command(root);
        command.env("GIT_LITERAL_PATHSPECS", "1");
        command
    }

    pub(crate) fn run(root: &Path, args: &[&str]) -> Result<(String, String, bool), GitError> {
        Self::run_cancellable(root, args, &CancelToken::none())
    }

    pub(crate) fn run_cancellable(
        root: &Path,
        args: &[&str],
        cancel: &CancelToken,
    ) -> Result<(String, String, bool), GitError> {
        let mut command = Self::command(root);
        command.args(args);
        GitProcess(command, cancel.clone()).run_text(GitProcess::TIMEOUT)
    }

    pub(crate) fn run_with_timeout(
        root: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<(String, String, bool), GitError> {
        let mut command = Self::command(root);
        command.args(args);
        GitProcess(command, CancelToken::none()).run_text(timeout)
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
        let output = GitProcess(command, CancelToken::none()).run(None, GitProcess::TIMEOUT)?;
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        Ok((output.stdout, stderr, output.status.success()))
    }

    pub(crate) fn output_with_input(
        root: &Path,
        args: &[&str],
        input: &[u8],
    ) -> Result<Output, GitError> {
        let mut command = Self::command(root);
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        GitProcess(command, CancelToken::none()).run(Some(input), GitProcess::TIMEOUT)
    }

    pub(crate) fn output(command: &mut Command) -> Result<Output, GitError> {
        GitProcess::clone_from(command).run(None, GitProcess::TIMEOUT)
    }

    pub(crate) fn spool(command: &mut Command) -> Result<tempfile::NamedTempFile, GitError> {
        GitProcess::clone_from(command).spool()
    }

    pub(crate) fn spool_into(command: &mut Command, file: &mut File) -> Result<(), GitError> {
        GitProcess::clone_from(command).spool_into(file)
    }

    pub(crate) fn error(stdout: &str, stderr: &str) -> GitError {
        let error = stderr.trim();
        GitError(
            if error.is_empty() {
                stdout.trim()
            } else {
                error
            }
            .into(),
        )
    }

    pub(crate) fn path_bytes(path: &Path) -> Vec<u8> {
        PlatformPathBytes::from(path).0
    }

    pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        PlatformPath::from(bytes).0
    }

    #[cfg(test)]
    pub(crate) fn local_env_vars() -> &'static [String] {
        GitProcess::local_env_vars()
    }
}

struct GitProcess(Command, CancelToken);

impl GitProcess {
    const TIMEOUT: Duration = Duration::from_secs(120);
    const IO_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
    const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

    fn local_env_vars() -> &'static [String] {
        static VARS: OnceLock<Vec<String>> = OnceLock::new();
        VARS.get_or_init(|| {
            let mut command =
                crate::storage::LocalCommand::command(GitExecutable::from(PlatformQuery(())).0);
            let _ = ConfiguredCommand::from(&mut command);
            command.args(["rev-parse", "--local-env-vars"]);
            let vars = Self(command, CancelToken::none())
                .run(None, Self::TIMEOUT)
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
                .filter(|vars| !vars.is_empty());
            vars.unwrap_or_else(|| GIT_ISOLATED_ENV_VARS.iter().map(|v| (*v).into()).collect())
        })
    }

    fn clone_from(command: &Command) -> Self {
        let mut cloned = crate::storage::LocalCommand::command(command.get_program());
        let _ = ConfiguredCommand::from(&mut cloned);
        cloned.args(command.get_args());
        if let Some(dir) = command.get_current_dir() {
            cloned.current_dir(dir);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => cloned.env(key, value),
                None => cloned.env_remove(key),
            };
        }
        Self(cloned, CancelToken::none())
    }

    fn run_text(self, timeout: Duration) -> Result<(String, String, bool), GitError> {
        let out = self.run(None, timeout)?;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        Ok((stdout, stderr, out.status.success()))
    }

    fn run(self, input: Option<&[u8]>, timeout: Duration) -> Result<Output, GitError> {
        self.run_bounded(input, timeout, Self::OUTPUT_LIMIT)
    }

    fn run_bounded(
        self,
        input: Option<&[u8]>,
        timeout: Duration,
        limit: usize,
    ) -> Result<Output, GitError> {
        let mut opts = BoundedProcessOptions::new(timeout, limit)
            .with_combined_limit(true)
            .with_grace(Duration::from_millis(500))
            .with_drain_timeout(Self::IO_DRAIN_TIMEOUT);
        if let Some(bytes) = input {
            opts = opts.with_stdin(bytes.to_vec());
        }
        BoundedProcess::run(self.0, opts, self.1.checker())
            .map(BoundedOutput::into_std_output)
            .map_err(GitError::from)
    }

    fn spool(self) -> Result<tempfile::NamedTempFile, GitError> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|e| GitError(format!("failed to create diff spool: {e}")))?;
        self.spool_into(file.as_file_mut())?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|e| GitError(format!("failed to rewind diff spool: {e}")))?;
        Ok(file)
    }

    fn spool_into(self, file: &mut File) -> Result<(), GitError> {
        let _ = AppendedDiffSpool::try_from(DiffSpoolAppend {
            file,
            limit: Self::OUTPUT_LIMIT,
            produce: |remaining| {
                let output = self.run_bounded(None, Self::TIMEOUT, remaining)?;
                if !output.status.success() {
                    return Err(GitCommand::error(
                        "",
                        &String::from_utf8_lossy(&output.stderr),
                    ));
                }
                Ok(output.stdout)
            },
        })?;
        Ok(())
    }
}

impl From<ProcessError> for GitError {
    fn from(error: ProcessError) -> Self {
        Self(match error {
            ProcessError::Spawn(e) => format!("failed to run git: {e}"),
            ProcessError::Io(e) => format!("failed to read git output: {e}"),
            ProcessError::Canceled => "git command canceled".into(),
            ProcessError::TimedOut => "git command timed out".into(),
            ProcessError::OutputLimitExceeded(_) => "git command output exceeded 32 MiB".into(),
            ProcessError::PipesRemainedOpen => "git output did not close".into(),
        })
    }
}
