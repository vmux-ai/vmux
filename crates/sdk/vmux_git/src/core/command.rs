use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::Duration;

use tempfile::NamedTempFile;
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
use crate::storage::LocalCommand;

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

const PROCESS_TIMEOUT: Duration = Duration::from_secs(120);
const IO_DRAIN_TIMEOUT: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT: usize = 32 * 1024 * 1024;

pub(crate) struct GitCommand(Command);

impl GitCommand {
    pub(crate) const MAX_DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
    pub(crate) const OPERATION_TIMEOUT: Duration = Duration::from_secs(900);

    pub(crate) fn command(root: &Path) -> Command {
        let mut command = LocalCommand::command(GitExecutable::from(PlatformQuery(())).0);
        let _ = ConfiguredCommand::from(&mut command);
        command.current_dir(root).args(DEFAULT_GIT_ARGS);
        GitEnv::scrub(&mut command);
        for variable in LocalEnvVars::default().0 {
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
        Ok(CommandText::try_from((root, args, &CancelToken::none()))?.0)
    }

    pub(crate) fn run_with_timeout(
        root: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<(String, String, bool), GitError> {
        let mut command = Self::command(root);
        command.args(args);
        Ok(CommandText::try_from((command, CancelToken::none(), timeout))?.0)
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
        let output = CommandOutput::try_from((command, None))?.0;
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
        Ok(CommandOutput::try_from((command, Some(input)))?.0)
    }

    pub(crate) fn output(command: &mut Command) -> Result<Output, GitError> {
        Ok(CommandOutput::try_from((ClonedCommand::from(&*command).0, None))?.0)
    }

    pub(crate) fn spool_into(command: &mut Command, file: &mut File) -> Result<(), GitError> {
        let _ = SpoolAppend::try_from((&*command, file))?;
        Ok(())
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
        LocalEnvVars::default().0
    }
}

pub(crate) struct SpooledDiff(pub(crate) NamedTempFile);

impl TryFrom<&Command> for SpooledDiff {
    type Error = GitError;

    fn try_from(command: &Command) -> Result<Self, Self::Error> {
        let mut file = NamedTempFile::new()
            .map_err(|e| GitError(format!("failed to create diff spool: {e}")))?;
        let _ = SpoolAppend::try_from((command, file.as_file_mut()))?;
        file.as_file_mut()
            .seek(SeekFrom::Start(0))
            .map_err(|e| GitError(format!("failed to rewind diff spool: {e}")))?;
        Ok(Self(file))
    }
}

struct SpoolAppend;

impl TryFrom<(&Command, &mut File)> for SpoolAppend {
    type Error = GitError;

    fn try_from((command, file): (&Command, &mut File)) -> Result<Self, Self::Error> {
        let cloned = ClonedCommand::from(command).0;
        let _ = AppendedDiffSpool::try_from(DiffSpoolAppend {
            file,
            limit: OUTPUT_LIMIT,
            produce: |remaining| {
                let output = CommandOutput::try_from(ProcessSpec {
                    command: cloned,
                    cancel: CancelToken::none(),
                    input: None,
                    timeout: PROCESS_TIMEOUT,
                    limit: remaining,
                })?
                .0;
                if !output.status.success() {
                    return Err(GitCommand::error(
                        "",
                        &String::from_utf8_lossy(&output.stderr),
                    ));
                }
                Ok(output.stdout)
            },
        })?;
        Ok(Self)
    }
}

struct LocalEnvVars(&'static [String]);

impl Default for LocalEnvVars {
    fn default() -> Self {
        static VARS: OnceLock<Vec<String>> = OnceLock::new();
        let vars = VARS.get_or_init(|| {
            let mut command = LocalCommand::command(GitExecutable::from(PlatformQuery(())).0);
            let _ = ConfiguredCommand::from(&mut command);
            command.args(["rev-parse", "--local-env-vars"]);
            let vars = CommandOutput::try_from(ProcessSpec {
                command,
                cancel: CancelToken::none(),
                input: None,
                timeout: PROCESS_TIMEOUT,
                limit: OUTPUT_LIMIT,
            })
            .ok()
            .map(|output| output.0)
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
        });
        Self(vars)
    }
}

struct ClonedCommand(Command);

impl From<&Command> for ClonedCommand {
    fn from(command: &Command) -> Self {
        let mut cloned = LocalCommand::command(command.get_program());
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
        Self(cloned)
    }
}

struct ProcessSpec<'a> {
    command: Command,
    cancel: CancelToken,
    input: Option<&'a [u8]>,
    timeout: Duration,
    limit: usize,
}

struct CommandOutput(Output);

impl TryFrom<(Command, Option<&[u8]>)> for CommandOutput {
    type Error = GitError;

    fn try_from((command, input): (Command, Option<&[u8]>)) -> Result<Self, Self::Error> {
        Self::try_from(ProcessSpec {
            command,
            cancel: CancelToken::none(),
            input,
            timeout: PROCESS_TIMEOUT,
            limit: OUTPUT_LIMIT,
        })
    }
}

impl TryFrom<ProcessSpec<'_>> for CommandOutput {
    type Error = GitError;

    fn try_from(spec: ProcessSpec<'_>) -> Result<Self, Self::Error> {
        let mut opts = BoundedProcessOptions::new(spec.timeout, spec.limit)
            .with_combined_limit(true)
            .with_grace(Duration::from_millis(500))
            .with_drain_timeout(IO_DRAIN_TIMEOUT);
        if let Some(bytes) = spec.input {
            opts = opts.with_stdin(bytes.to_vec());
        }
        BoundedProcess::run(spec.command, opts, spec.cancel.checker())
            .map(BoundedOutput::into_std_output)
            .map(Self)
            .map_err(GitError::from)
    }
}

pub(crate) struct CommandText(pub(crate) (String, String, bool));

impl TryFrom<(&Path, &[&str], &CancelToken)> for CommandText {
    type Error = GitError;

    fn try_from((root, args, cancel): (&Path, &[&str], &CancelToken)) -> Result<Self, Self::Error> {
        let mut command = GitCommand::command(root);
        command.args(args);
        Self::try_from((command, cancel.clone(), PROCESS_TIMEOUT))
    }
}

impl TryFrom<(Command, CancelToken, Duration)> for CommandText {
    type Error = GitError;

    fn try_from(
        (command, cancel, timeout): (Command, CancelToken, Duration),
    ) -> Result<Self, Self::Error> {
        let out = CommandOutput::try_from(ProcessSpec {
            command,
            cancel,
            input: None,
            timeout,
            limit: OUTPUT_LIMIT,
        })?
        .0;
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        Ok(Self((stdout, stderr, out.status.success())))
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
