use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use vmux_job::blocking::CancelToken;
use vmux_job::process::{BoundedProcess, BoundedProcessOptions, ProcessError};

use crate::platform::{ConfiguredCommand, GhExecutable, PlatformQuery};

pub(super) struct GitHubCli(pub(super) PathBuf, pub(super) CancelToken);

impl GitHubCli {
    const TIMEOUT: Duration = Duration::from_secs(30);
    const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

    pub(super) fn submit_review(
        &self,
        pr_number: u64,
        payload_json: &str,
    ) -> Result<String, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/reviews");
        let mut command = self.base_command();
        command.args(["api", &endpoint, "--method", "POST", "--input", "-"]);
        Self::run_with_stdin(command, Some(payload_json), Self::TIMEOUT, &self.1)
            .map(|_| format!("Submitted GitHub review for PR #{pr_number}"))
    }

    pub(super) fn fetch_pr_view_json(&self, pr_override: Option<u64>) -> Result<Vec<u8>, String> {
        let mut view = self.base_command();
        view.arg("pr").arg("view");
        if let Some(num) = pr_override {
            view.arg(num.to_string());
        }
        view.args(["--json", "number,title,url,state"]);
        Self::run_with_stdin(view, None, Self::TIMEOUT, &self.1)
    }

    pub(super) fn fetch_pr_comments_json(&self, pr_number: u64) -> Result<Vec<u8>, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/comments");
        let mut comments = self.base_command();
        comments.args(["api", &endpoint, "--paginate"]);
        Self::run_with_stdin(comments, None, Self::TIMEOUT, &self.1)
    }

    fn base_command(&self) -> Command {
        let mut command =
            crate::storage::LocalCommand::command(GhExecutable::from(PlatformQuery(())).0);
        let _ = ConfiguredCommand::from(&mut command);
        command
            .current_dir(&self.0)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0");
        command
    }

    fn run_with_stdin(
        command: Command,
        payload: Option<&str>,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, String> {
        let mut options = BoundedProcessOptions::new(timeout, Self::MAX_OUTPUT_BYTES)
            .with_grace(Duration::from_millis(200));
        if let Some(body) = payload {
            options = options.with_stdin(body.as_bytes().to_vec());
        }
        let output =
            BoundedProcess::run(command, options, cancel.checker()).map_err(
                |error| match error {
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
                },
            )?;
        if !output.status.success() {
            let err_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if err_text.is_empty() {
                format!("gh api exited with {}", output.status)
            } else {
                err_text
            });
        }
        Ok(output.stdout)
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
        let error = GitHubCli::run_with_stdin(
            command,
            Some(&large_payload),
            Duration::from_millis(200),
            &CancelToken::none(),
        )
        .unwrap_err();
        assert!(error.contains("timed out"), "unexpected error: {error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
