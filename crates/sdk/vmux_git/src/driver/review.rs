use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct GitReviewDriver;

impl GitReviewDriver {
    const TIMEOUT: Duration = Duration::from_secs(30);

    pub(crate) fn submit_github_review(
        repo_root: &Path,
        pr_number: u64,
        payload_json: &str,
    ) -> Result<String, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/reviews");
        let mut child = Command::new("gh")
            .current_dir(repo_root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["api", &endpoint, "--method", "POST", "--input", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("failed to launch gh CLI: {error}"))?;
        if let Some(mut stdin) = child.stdin.take()
            && let Err(error) = stdin.write_all(payload_json.as_bytes())
            && error.kind() != ErrorKind::BrokenPipe
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("failed to write review payload to gh: {error}"));
        }
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        std::thread::scope(|scope| {
            let stdout_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut pipe) = stdout.take() {
                    let _ = pipe.read_to_end(&mut buf);
                }
                buf
            });
            let stderr_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut pipe) = stderr.take() {
                    let _ = pipe.read_to_end(&mut buf);
                }
                buf
            });
            let deadline = Instant::now() + Self::TIMEOUT;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) => {
                        if Instant::now() >= deadline {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = stdout_reader.join();
                            let _ = stderr_reader.join();
                            return Err("gh CLI review submission timed out after 30s".to_string());
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(error) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!("failed to wait for gh CLI: {error}"));
                    }
                }
            };
            let _ = stdout_reader.join();
            let err_bytes = stderr_reader.join().unwrap_or_default();
            if !status.success() {
                let err_text = String::from_utf8_lossy(&err_bytes).trim().to_string();
                return Err(if err_text.is_empty() {
                    format!("gh api exited with {status}")
                } else {
                    err_text
                });
            }
            Ok(format!("Submitted GitHub review for PR #{pr_number}"))
        })
    }
}
