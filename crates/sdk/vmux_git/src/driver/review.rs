use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use vmux_job::blocking::BlockingCancellation;

pub(crate) struct GitReviewDriver;

impl GitReviewDriver {
    const TIMEOUT: Duration = Duration::from_secs(30);
    const MAX_OUTPUT_BYTES: u64 = 1024 * 1024;

    pub(crate) fn submit_github_review(
        repo_root: &Path,
        pr_number: u64,
        payload_json: &str,
    ) -> Result<String, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/reviews");
        let mut command = Command::new("gh");
        command
            .current_dir(repo_root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["api", &endpoint, "--method", "POST", "--input", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Self::run_with_stdin(command, Some(payload_json), Self::TIMEOUT)
            .map(|_| format!("Submitted GitHub review for PR #{pr_number}"))
    }

    pub(crate) fn fetch_pr_view_json(
        repo_root: &Path,
        pr_override: Option<u64>,
    ) -> Result<Vec<u8>, String> {
        let mut view = Command::new("gh");
        view.current_dir(repo_root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("pr")
            .arg("view");
        if let Some(num) = pr_override {
            view.arg(num.to_string());
        }
        view.args(["--json", "number,title,url,state"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Self::run_with_stdin(view, None, Self::TIMEOUT)
    }

    pub(crate) fn fetch_pr_comments_json(
        repo_root: &Path,
        pr_number: u64,
    ) -> Result<Vec<u8>, String> {
        let endpoint = format!("repos/{{owner}}/{{repo}}/pulls/{pr_number}/comments");
        let mut comments_cmd = Command::new("gh");
        comments_cmd
            .current_dir(repo_root)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .args(["api", &endpoint, "--paginate"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Self::run_with_stdin(comments_cmd, None, Self::TIMEOUT)
    }

    fn kill_group(child: &mut Child) {
        #[cfg(unix)]
        {
            let pid = child.id() as libc::pid_t;
            if pid > 0 {
                let _ = unsafe { libc::killpg(pid, libc::SIGKILL) };
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    fn run_with_stdin(
        mut command: Command,
        payload: Option<&str>,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|error| format!("failed to launch gh CLI: {error}"))?;
        let mut stdin = child.stdin.take();
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let payload_bytes = payload.map(str::as_bytes);
        std::thread::scope(|scope| {
            let stdin_writer = scope.spawn(move || -> std::io::Result<()> {
                if let (Some(mut pipe), Some(bytes)) = (stdin.take(), payload_bytes)
                    && let Err(error) = pipe.write_all(bytes)
                    && error.kind() != ErrorKind::BrokenPipe
                {
                    return Err(error);
                }
                Ok(())
            });
            let stdout_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(pipe) = stdout.take() {
                    let _ = pipe.take(Self::MAX_OUTPUT_BYTES).read_to_end(&mut buf);
                }
                buf
            });
            let stderr_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(pipe) = stderr.take() {
                    let _ = pipe.take(Self::MAX_OUTPUT_BYTES).read_to_end(&mut buf);
                }
                buf
            });
            let deadline = Instant::now() + timeout;
            let status = loop {
                if BlockingCancellation::canceled() {
                    Self::kill_group(&mut child);
                    let _ = stdin_writer.join();
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    return Err("gh CLI review command canceled".to_string());
                }
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if Instant::now() >= deadline => {
                        Self::kill_group(&mut child);
                        let _ = stdin_writer.join();
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!(
                            "gh CLI review command timed out after {}s",
                            timeout.as_secs()
                        ));
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                    Err(error) => {
                        Self::kill_group(&mut child);
                        let _ = stdin_writer.join();
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!("failed to wait for gh CLI: {error}"));
                    }
                }
            };
            let write_result = stdin_writer.join().unwrap_or(Ok(()));
            let out_bytes = stdout_reader.join().unwrap_or_default();
            let err_bytes = stderr_reader.join().unwrap_or_default();
            if !status.success() {
                let err_text = String::from_utf8_lossy(&err_bytes).trim().to_string();
                return Err(if err_text.is_empty() {
                    format!("gh api exited with {status}")
                } else {
                    err_text
                });
            }
            write_result
                .map_err(|error| format!("failed to write review payload to gh: {error}"))?;
            Ok(out_bytes)
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn large_stdin_to_stalled_process_times_out_without_deadlocking() {
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 30"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let large_payload = "x".repeat(512 * 1024);
        let started = Instant::now();
        let error = GitReviewDriver::run_with_stdin(
            command,
            Some(&large_payload),
            Duration::from_millis(200),
        )
        .unwrap_err();
        assert!(error.contains("timed out"), "unexpected error: {error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
