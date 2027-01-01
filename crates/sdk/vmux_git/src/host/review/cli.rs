use std::process::Command;
use std::time::Duration;

use vmux_job::process::{BoundedProcess, BoundedProcessOptions, ProcessError};
use vmux_job::worker::CancelToken;

pub(super) struct GitHubCli(pub(super) Vec<u8>);

impl GitHubCli {
    pub(super) const TIMEOUT: Duration = Duration::from_secs(30);
    const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
}

impl TryFrom<(Command, Option<&str>, Duration, &CancelToken)> for GitHubCli {
    type Error = String;

    fn try_from(
        (command, payload, timeout, cancel): (Command, Option<&str>, Duration, &CancelToken),
    ) -> Result<Self, Self::Error> {
        let options = BoundedProcessOptions {
            grace: Duration::from_millis(200),
            stdin: payload.map(|body| body.as_bytes().to_vec()),
            ..BoundedProcessOptions::from((timeout, Self::MAX_OUTPUT_BYTES))
        };
        let cancel_check = cancel.clone();
        let output =
            BoundedProcess::try_from((command, options, move || bool::from(&cancel_check)))
                .map(|process| process.0)
                .map_err(|error| match error {
                    ProcessError::Spawn(error) => format!("failed to launch gh CLI: {error}"),
                    ProcessError::Io(error) => {
                        format!("failed to communicate with gh CLI: {error}")
                    }
                    ProcessError::Canceled => "gh CLI review command canceled".to_string(),
                    ProcessError::TimedOut => format!(
                        "gh CLI review command timed out after {}s",
                        timeout.as_secs()
                    ),
                    ProcessError::OutputLimitExceeded(_) => {
                        "gh CLI review output exceeded limit".to_string()
                    }
                    ProcessError::PipesRemainedOpen => {
                        "gh CLI review output did not close".to_string()
                    }
                })?;
        if !output.status.success() {
            let err_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if err_text.is_empty() {
                format!("gh api exited with {}", output.status)
            } else {
                err_text
            });
        }
        Ok(Self(output.stdout))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn large_stdin_to_stalled_process_times_out_without_deadlocking() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30"]);
        let large_payload = "x".repeat(512 * 1024);
        let started = Instant::now();
        let error = GitHubCli::try_from((
            command,
            Some(large_payload.as_str()),
            Duration::from_millis(200),
            &CancelToken::default(),
        ))
        .err()
        .unwrap();
        assert!(error.contains("timed out"), "unexpected error: {error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
