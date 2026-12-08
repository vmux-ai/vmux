use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub(crate) struct GitReviewDriver;

impl GitReviewDriver {
    pub(crate) fn submit_github_review(
        repo_root: &Path,
        pr_number: u64,
        payload_json: &str,
    ) -> Result<String, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/reviews");
        let mut child = Command::new("gh")
            .current_dir(repo_root)
            .args(["api", &endpoint, "--method", "POST", "--input", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("failed to launch gh CLI: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(payload_json.as_bytes())
                .map_err(|error| format!("failed to write review payload to gh: {error}"))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|error| format!("failed to wait for gh CLI: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                format!("gh api exited with {}", output.status)
            } else {
                stderr
            });
        }
        Ok(format!("Submitted GitHub review for PR #{pr_number}"))
    }
}
