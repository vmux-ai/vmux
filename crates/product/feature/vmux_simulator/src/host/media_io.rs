use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use vmux_ecs::time::Clock;

use super::device::{AccessibilityTree, PngHeader};
use crate::platform::{Host, SimulatorPlatform};

const CONSOLE_LOG_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LOG_STDOUT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LOG_STDERR_BYTES: u64 = 256 * 1024;
const UI_CONFIG_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

pub(crate) struct AxeCapture {
    pub(crate) axe: PathBuf,
    pub(crate) udid: String,
}

impl AxeCapture {
    pub(crate) fn point_size(&self) -> Option<(f32, f32)> {
        let output = Command::new(&self.axe)
            .args(["describe-ui", "--udid", &self.udid])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Option::<(f32, f32)>::from(AccessibilityTree(&output.stdout))
    }

    pub(crate) fn pixel_size(&self) -> Option<(u32, u32)> {
        let path = std::env::temp_dir().join(format!(
            "vmux-simulator-{}-{}.png",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let mut status = None;
        for attempt in 0..5 {
            match Command::new(&self.axe)
                .args(["screenshot", "--udid", &self.udid, "--output"])
                .arg(&path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(result) => {
                    status = Some(result);
                    break;
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy && attempt < 4 =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
        let status = status?;
        if !status.success() {
            let _ = fs::remove_file(path);
            return None;
        }
        let bytes = MediaFile(&path).read_bytes();
        let _ = fs::remove_file(path);
        Option::<(u32, u32)>::from(PngHeader(&bytes.ok()?))
    }

    pub(crate) fn screenshot(&self, path: &Path) -> Result<Vec<u8>, String> {
        let output = Command::new(&self.axe)
            .stdin(Stdio::null())
            .args(["screenshot", "--udid", &self.udid, "--output"])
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
        MediaFile(path)
            .read_bytes()
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
    }
}

pub(crate) struct VideoRecorder {
    pub(crate) udid: String,
    pub(crate) output: PathBuf,
}

impl VideoRecorder {
    pub(crate) fn start(&self) -> Result<Child, String> {
        let raw = self.output.to_string_lossy();
        if raw.is_empty() || raw.starts_with('-') {
            return Err("invalid simulator recording output path".to_string());
        }
        if let Some(parent) = self.output.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create recording directory: {error}"))?;
        }
        Command::new("xcrun")
            .args([
                "simctl",
                "io",
                &self.udid,
                "recordVideo",
                "--codec=h264",
                "--force",
                "--",
            ])
            .arg(&self.output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start simulator video recording: {error}"))
    }

    pub(crate) fn stop(child: &mut Child) -> Result<(), String> {
        Host::interrupt_child(child);
        let deadline = Clock::real().now() + Duration::from_secs(5);
        while Clock::real().now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() || Host::was_interrupted(status) {
                        return Ok(());
                    }
                    return Err(format!("simulator recording exited with {status}"));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(error) => {
                    return Err(format!("could not wait for simulator recording: {error}"));
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        Err("simulator recording timed out during stop and was force-killed".to_string())
    }

    pub(crate) fn verify_output(path: &Path) -> Result<(), String> {
        let metadata = fs::metadata(path).map_err(|error| {
            format!(
                "simulator recording output missing at {}: {error}",
                path.display()
            )
        })?;
        if metadata.len() == 0 {
            return Err(format!(
                "simulator recording output is empty at {}",
                path.display()
            ));
        }
        Ok(())
    }
}

struct BoundedCommand {
    command: Command,
    timeout: Duration,
    max_stdout: u64,
}

impl BoundedCommand {
    fn kill_process_group_child(child: &mut Child) {
        Host::kill_process_group(child);
        let _ = child.kill();
        let _ = child.wait();
    }

    fn run(mut self) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
        Host::configure_process_group(&mut self.command);
        let mut child = self
            .command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not read simulator console logs: {error}"))?;
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let max_stdout = self.max_stdout;
        let timeout = self.timeout;
        std::thread::scope(|scope| {
            let stdout_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut pipe) = stdout.take() {
                    let _ = (&mut pipe).take(max_stdout + 1).read_to_end(&mut buf);
                    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                }
                buf
            });
            let stderr_reader = scope.spawn(move || {
                let mut buf = Vec::new();
                if let Some(mut pipe) = stderr.take() {
                    let _ = (&mut pipe).take(MAX_LOG_STDERR_BYTES).read_to_end(&mut buf);
                    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                }
                buf
            });
            let deadline = Clock::real().now() + timeout;
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break status,
                    Ok(None) if Clock::real().now() >= deadline => {
                        Self::kill_process_group_child(&mut child);
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!(
                            "simulator console logs timed out after {}s",
                            timeout.as_secs()
                        ));
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                    Err(error) => {
                        Self::kill_process_group_child(&mut child);
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!(
                            "could not wait for simulator console logs: {error}"
                        ));
                    }
                }
            };
            let mut out = stdout_reader.join().unwrap_or_default();
            if out.len() as u64 > max_stdout {
                out.truncate(max_stdout as usize);
            }
            let err = stderr_reader.join().unwrap_or_default();
            Ok((out, err, status.success()))
        })
    }
}

pub(crate) struct SimctlLogs {
    pub(crate) udid: String,
}

impl SimctlLogs {
    pub(crate) fn read(
        &self,
        seconds: u32,
        filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, String> {
        let clamped_secs = seconds.clamp(1, 300);
        let mut command = Command::new("xcrun");
        command.args([
            "simctl",
            "spawn",
            &self.udid,
            "log",
            "show",
            "--last",
            &format!("{clamped_secs}s"),
            "--style",
            "compact",
        ]);
        let (stdout, stderr, ok) = BoundedCommand {
            command,
            timeout: CONSOLE_LOG_TIMEOUT,
            max_stdout: MAX_LOG_STDOUT_BYTES,
        }
        .run()?;
        if !ok {
            return Err(format!(
                "simulator console logs failed: {}",
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        let needle = filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let mut lines: Vec<String> = String::from_utf8_lossy(&stdout)
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter(|line| {
                needle
                    .as_deref()
                    .is_none_or(|query| line.to_ascii_lowercase().contains(query))
            })
            .map(str::to_owned)
            .collect();
        let cap = limit.clamp(1, 500);
        if lines.len() > cap {
            let drain = lines.len() - cap;
            lines.drain(..drain);
        }
        Ok(lines)
    }
}

pub(crate) struct SimctlUiConfig {
    pub(crate) udid: String,
}

impl SimctlUiConfig {
    pub(crate) fn set_appearance(&self, appearance: &str) -> Result<(), String> {
        if !matches!(appearance, "light" | "dark") {
            return Err(format!("invalid simulator appearance: {appearance}"));
        }
        let mut command = Command::new("xcrun");
        command.args(["simctl", "ui", &self.udid, "appearance", appearance]);
        let (_, stderr, ok) = BoundedCommand {
            command,
            timeout: UI_CONFIG_TIMEOUT,
            max_stdout: MAX_LOG_STDERR_BYTES,
        }
        .run()
        .map_err(|error| format!("could not set simulator appearance: {error}"))?;
        if !ok {
            return Err(format!(
                "could not set simulator appearance: {}",
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        Ok(())
    }

    pub(crate) fn set_content_size(&self, content_size: &str) -> Result<(), String> {
        if !matches!(
            content_size,
            "extra-small"
                | "small"
                | "medium"
                | "large"
                | "extra-large"
                | "extra-extra-large"
                | "extra-extra-extra-large"
                | "accessibility-medium"
                | "accessibility-large"
                | "accessibility-extra-large"
                | "accessibility-extra-extra-large"
                | "accessibility-extra-extra-extra-large"
        ) {
            return Err(format!("invalid simulator content_size: {content_size}"));
        }
        let mut command = Command::new("xcrun");
        command.args(["simctl", "ui", &self.udid, "content_size", content_size]);
        let (_, stderr, ok) = BoundedCommand {
            command,
            timeout: UI_CONFIG_TIMEOUT,
            max_stdout: MAX_LOG_STDERR_BYTES,
        }
        .run()
        .map_err(|error| format!("could not set simulator content_size: {error}"))?;
        if !ok {
            return Err(format!(
                "could not set simulator content_size: {}",
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        Ok(())
    }
}

pub(crate) struct MediaFile<'a>(pub(crate) &'a Path);

impl MediaFile<'_> {
    pub(crate) fn read_bytes(&self) -> Result<Vec<u8>, String> {
        vmux_path::BoundedFile::read_regular(self.0, MAX_MEDIA_READ_BYTES)
            .map_err(|error| format!("could not read {}: {error}", self.0.display()))
    }

    pub(crate) fn write_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        vmux_path::AtomicFile::write(self.0, bytes)
            .map_err(|error| format!("could not write {}: {error}", self.0.display()))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn read_bytes_rejects_symlinks_and_fifos() {
        let dir = std::env::temp_dir().join(format!(
            "vmux-sim-media-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let target = dir.join("target.bin");
        fs::write(&target, b"hello").unwrap();
        let link = dir.join("link.bin");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(MediaFile(&link).read_bytes().is_err());

        let fifo = dir.join("pipe.bin");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(MediaFile(&fifo).read_bytes().is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_output_times_out_and_caps_stdout() {
        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 30"]);
        let started = Clock::real().now();
        let err = BoundedCommand {
            command: slow,
            timeout: Duration::from_millis(150),
            max_stdout: 1024,
        }
        .run()
        .unwrap_err();
        assert!(err.contains("timed out"));
        assert!(Clock::real().now().saturating_duration_since(started) < Duration::from_secs(5));

        let mut noisy = Command::new("sh");
        noisy.args(["-c", "head -c 4096 /dev/zero | tr '\\0' 'a'"]);
        let (out, _, ok) = BoundedCommand {
            command: noisy,
            timeout: Duration::from_secs(5),
            max_stdout: 512,
        }
        .run()
        .unwrap();
        assert!(ok);
        assert_eq!(out.len(), 512);
    }
}
