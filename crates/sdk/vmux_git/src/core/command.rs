use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;
use std::time::Duration;

use tempfile::NamedTempFile;
use vmux_job::process::{
    BoundedProcess, BoundedProcessOptions, GIT_ISOLATED_ENV_VARS, GitEnv, ProcessError,
};
use vmux_job::worker::CancelToken;

use crate::core::repository::GitError;
use crate::platform::{
    AppendedDiffSpool, ConfiguredCommand, DiffSpoolAppend, GitExecutable, PlatformQuery,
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

pub(crate) struct GitCommand(pub(crate) Command);

impl GitCommand {
    pub(crate) const MAX_DIFF_FILE_BYTES: u64 = 2 * 1024 * 1024;
    pub(crate) const OPERATION_TIMEOUT: Duration = Duration::from_secs(900);

    #[cfg(test)]
    pub(crate) fn local_env_vars() -> &'static [String] {
        LocalEnvVars::default().0
    }
}

impl From<&Path> for GitCommand {
    fn from(root: &Path) -> Self {
        let mut command =
            GitEnv::from(LocalCommand::from(GitExecutable::from(PlatformQuery(())).0).0).0;
        let _ = ConfiguredCommand::from(&mut command);
        command.current_dir(root).args(DEFAULT_GIT_ARGS);
        for variable in LocalEnvVars::default().0 {
            command.env_remove(variable);
        }
        Self(command)
    }
}

impl From<(&str, &str)> for GitError {
    fn from((stdout, stderr): (&str, &str)) -> Self {
        let error = stderr.trim();
        Self(
            if error.is_empty() {
                stdout.trim()
            } else {
                error
            }
            .into(),
        )
    }
}

impl From<&Output> for GitError {
    fn from(output: &Output) -> Self {
        Self::from((
            String::from_utf8_lossy(&output.stdout).as_ref(),
            String::from_utf8_lossy(&output.stderr).as_ref(),
        ))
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

pub(crate) struct SpoolAppend;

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
                    cancel: CancelToken::default(),
                    input: None,
                    timeout: PROCESS_TIMEOUT,
                    limit: remaining,
                })?
                .0;
                if !output.status.success() {
                    return Err(GitError::from((
                        "",
                        String::from_utf8_lossy(&output.stderr).as_ref(),
                    )));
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
            let mut command = LocalCommand::from(GitExecutable::from(PlatformQuery(())).0).0;
            let _ = ConfiguredCommand::from(&mut command);
            command.args(["rev-parse", "--local-env-vars"]);
            let vars = CommandOutput::try_from(ProcessSpec {
                command,
                cancel: CancelToken::default(),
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
        let mut cloned = LocalCommand::from(command.get_program()).0;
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

pub(crate) struct CommandOutput(pub(crate) Output);

impl TryFrom<&mut Command> for CommandOutput {
    type Error = GitError;

    fn try_from(command: &mut Command) -> Result<Self, Self::Error> {
        Self::try_from((ClonedCommand::from(&*command).0, None))
    }
}

impl TryFrom<(&Path, &[&str])> for CommandOutput {
    type Error = GitError;

    fn try_from((root, args): (&Path, &[&str])) -> Result<Self, Self::Error> {
        let mut command = GitCommand::from(root).0;
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        Self::try_from((command, None))
    }
}

impl TryFrom<(&Path, &[&str], &[u8])> for CommandOutput {
    type Error = GitError;

    fn try_from((root, args, input): (&Path, &[&str], &[u8])) -> Result<Self, Self::Error> {
        let mut command = GitCommand::from(root).0;
        command.env("GIT_OPTIONAL_LOCKS", "0").args(args);
        Self::try_from((command, Some(input)))
    }
}

impl TryFrom<(Command, Option<&[u8]>)> for CommandOutput {
    type Error = GitError;

    fn try_from((command, input): (Command, Option<&[u8]>)) -> Result<Self, Self::Error> {
        Self::try_from(ProcessSpec {
            command,
            cancel: CancelToken::default(),
            input,
            timeout: PROCESS_TIMEOUT,
            limit: OUTPUT_LIMIT,
        })
    }
}

impl TryFrom<ProcessSpec<'_>> for CommandOutput {
    type Error = GitError;

    fn try_from(spec: ProcessSpec<'_>) -> Result<Self, Self::Error> {
        let opts = BoundedProcessOptions {
            combined_limit: true,
            grace: Duration::from_millis(500),
            drain_timeout: IO_DRAIN_TIMEOUT,
            stdin: spec.input.map(<[u8]>::to_vec),
            ..BoundedProcessOptions::from((spec.timeout, spec.limit))
        };
        let cancel_check = spec.cancel.clone();
        BoundedProcess::try_from((spec.command, opts, move || bool::from(&cancel_check)))
            .map(|process| Output::from(process.0))
            .map(Self)
            .map_err(GitError::from)
    }
}

#[derive(Debug)]
pub(crate) struct CommandText(pub(crate) (String, String, bool));

impl From<CommandOutput> for CommandText {
    fn from(output: CommandOutput) -> Self {
        let stdout = String::from_utf8_lossy(&output.0.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&output.0.stderr).into_owned();
        Self((stdout, stderr, output.0.status.success()))
    }
}

impl TryFrom<(&Path, &[&str])> for CommandText {
    type Error = GitError;

    fn try_from((root, args): (&Path, &[&str])) -> Result<Self, Self::Error> {
        Self::try_from((root, args, &CancelToken::default()))
    }
}

impl TryFrom<(&Path, &[&str], Duration)> for CommandText {
    type Error = GitError;

    fn try_from((root, args, timeout): (&Path, &[&str], Duration)) -> Result<Self, Self::Error> {
        let mut command = GitCommand::from(root).0;
        command.args(args);
        Self::try_from((command, CancelToken::default(), timeout))
    }
}

impl TryFrom<(&Path, &[&str], &CancelToken)> for CommandText {
    type Error = GitError;

    fn try_from((root, args, cancel): (&Path, &[&str], &CancelToken)) -> Result<Self, Self::Error> {
        let mut command = GitCommand::from(root).0;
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
