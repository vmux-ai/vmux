use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::Duration;

use vmux_job::blocking::BlockingCancellation;
use vmux_job::process::{
    BoundedOutput, BoundedProcess, BoundedProcessOptions, GIT_ISOLATED_ENV_VARS, GitEnv,
    ProcessError,
};

use crate::core::repository::GitError;
use crate::platform::{GitPlatform, Host};

pub(crate) struct GitCommand(Command);

impl GitCommand {
    pub(crate) const MAX_DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
    pub(crate) const OPERATION_TIMEOUT: Duration = Duration::from_secs(900);

    pub(crate) fn command(root: &Path) -> Command {
        let mut command = Command::new(Host::git_executable());
        Host::configure_command(&mut command);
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
        Self::run_with_timeout(root, args, GitProcess::TIMEOUT)
    }

    pub(crate) fn run_with_timeout(
        root: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<(String, String, bool), GitError> {
        let mut command = Self::command(root);
        command.args(args);
        let output = GitProcess(command).run(None, timeout)?;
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
        let output = GitProcess(command).run(None, GitProcess::TIMEOUT)?;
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
        GitProcess(command).run(Some(input), GitProcess::TIMEOUT)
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
        GitError(if error.is_empty() {
            stdout.trim().to_string()
        } else {
            error.to_string()
        })
    }

    pub(crate) fn path_bytes(path: &Path) -> Vec<u8> {
        Host::path_bytes(path)
    }

    pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
        Host::path_from_bytes(bytes)
    }

    #[cfg(test)]
    pub(crate) fn local_env_vars() -> &'static [String] {
        GitProcess::local_env_vars()
    }
}

struct GitProcess(Command);

impl GitProcess {
    const TIMEOUT: Duration = Duration::from_secs(120);
    const IO_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
    const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

    fn local_env_vars() -> &'static [String] {
        static VARS: OnceLock<Vec<String>> = OnceLock::new();
        VARS.get_or_init(|| {
            let mut command = Command::new(Host::git_executable());
            Host::configure_command(&mut command);
            command.args(["rev-parse", "--local-env-vars"]);
            Self(command)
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
                .filter(|vars| !vars.is_empty())
                .unwrap_or_else(|| {
                    GIT_ISOLATED_ENV_VARS
                        .iter()
                        .map(|variable| (*variable).to_string())
                        .collect()
                })
        })
    }

    fn clone_from(command: &Command) -> Self {
        let mut cloned = Command::new(command.get_program());
        Host::configure_command(&mut cloned);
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
        Self(cloned)
    }

    fn run(self, input: Option<&[u8]>, timeout: Duration) -> Result<Output, GitError> {
        self.run_bounded(input, timeout, Self::OUTPUT_LIMIT)
    }

    fn run_bounded(
        self,
        input: Option<&[u8]>,
        timeout: Duration,
        output_limit: usize,
    ) -> Result<Output, GitError> {
        let mut options = BoundedProcessOptions::new(timeout, output_limit)
            .with_combined_limit(true)
            .with_grace(Duration::from_millis(500))
            .with_drain_timeout(Self::IO_DRAIN_TIMEOUT);
        if let Some(bytes) = input {
            options = options.with_stdin(bytes.to_vec());
        }
        BoundedProcess::run(self.0, options, BlockingCancellation::canceled)
            .map(BoundedOutput::into_std_output)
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

    fn spool(self) -> Result<tempfile::NamedTempFile, GitError> {
        let mut file = tempfile::NamedTempFile::new()
            .map_err(|error| GitError(format!("failed to create diff spool: {error}")))?;
        self.spool_into(file.as_file_mut())?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|error| GitError(format!("failed to rewind diff spool: {error}")))?;
        Ok(file)
    }

    fn spool_into(self, file: &mut File) -> Result<(), GitError> {
        Host::append_diff_spool(file, Self::OUTPUT_LIMIT, |remaining| {
            let output = self.run_bounded(None, Self::TIMEOUT, remaining)?;
            if !output.status.success() {
                return Err(GitCommand::error(
                    "",
                    &String::from_utf8_lossy(&output.stderr),
                ));
            }
            Ok(output.stdout)
        })
    }
}
