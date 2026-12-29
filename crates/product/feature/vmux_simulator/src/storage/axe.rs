use std::fs;
use std::io;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

pub(crate) struct AxeProcess<'a>(pub(crate) &'a Path);

impl AxeProcess<'_> {
    pub(crate) fn probe_version(&self) -> Result<Output, String> {
        Command::new(self.0)
            .arg("--version")
            .output()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn describe_ui(&self, udid: &str) -> Option<Vec<u8>> {
        let output = Command::new(self.0)
            .args(["describe-ui", "--udid", udid])
            .output()
            .ok()?;
        output.status.success().then_some(output.stdout)
    }

    pub(crate) fn key_combo(&self, udid: &str, key: u8) -> Result<(), String> {
        let output = Command::new(self.0)
            .args([
                "key-combo",
                "--modifiers",
                "227",
                "--key",
                &key.to_string(),
                "--udid",
                udid,
            ])
            .env("AXE_HID_STABILIZATION_MS", "200")
            .stdin(Stdio::null())
            .output()
            .map_err(|error| format!("could not send simulator clipboard shortcut: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!(
            "could not send simulator clipboard shortcut: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }

    pub(crate) fn run_batch(&self, udid: &str, steps: &[String]) -> Result<(), String> {
        let mut command = Command::new(self.0);
        command
            .arg("batch")
            .args(["--udid", udid])
            .env("AXE_HID_STABILIZATION_MS", "200")
            .stdin(Stdio::null());
        for step in steps {
            command.arg("--step").arg(step);
        }
        let output = command
            .output()
            .map_err(|error| format!("could not start AXe: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err(format!("AXe exited with {}", output.status));
        }
        Err(stderr)
    }

    pub(crate) fn spawn_stream(&self, udid: &str, scale: &str) -> io::Result<(Child, ChildStdout)> {
        let mut child = Command::new(self.0)
            .args(["stream-video", "--udid", udid])
            .args(["--format", "bgra"])
            .args(["--scale", scale])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = child.stdout.take().ok_or_else(|| {
            io::Error::other("simulator capture process did not provide a stdout pipe")
        })?;
        Ok((child, stdout))
    }
}

pub(crate) struct AxeScreenshot<'a>(pub(crate) &'a Path);

impl AxeScreenshot<'_> {
    pub(crate) fn capture_to(
        &self,
        udid: &str,
        path: &Path,
        max_bytes: u64,
    ) -> Result<Vec<u8>, String> {
        let output = Command::new(self.0)
            .stdin(Stdio::null())
            .args(["screenshot", "--udid", udid, "--output"])
            .arg(path)
            .output()
            .map_err(|error| format!("could not capture simulator screenshot: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not capture simulator screenshot: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let _ = fs::symlink_metadata(path)
            .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
        vmux_path::BoundedFile::read_regular(path, max_bytes)
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
    }

    pub(crate) fn capture_temp(
        &self,
        udid: &str,
        temp: &Path,
        max_bytes: u64,
    ) -> Result<Vec<u8>, String> {
        let captured = self.capture_to(udid, temp, max_bytes);
        let _ = fs::remove_file(temp);
        captured
    }

    pub(crate) fn capture_temp_retrying(
        &self,
        udid: &str,
        temp: &Path,
        max_bytes: u64,
    ) -> Option<Vec<u8>> {
        let mut status = None;
        for attempt in 0..5 {
            match Command::new(self.0)
                .args(["screenshot", "--udid", udid, "--output"])
                .arg(temp)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(result) => {
                    status = Some(result);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy && attempt < 4 => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
        let status = status?;
        if !status.success() {
            let _ = fs::remove_file(temp);
            return None;
        }
        let bytes = vmux_path::BoundedFile::read_regular(temp, max_bytes);
        let _ = fs::remove_file(temp);
        bytes.ok()
    }
}
