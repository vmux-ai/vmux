use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use vmux_ecs::time::Clock;
use vmux_job::Job;

use super::device::{AccessibilityTree, PngHeader};
use crate::platform::{Host, SimulatorPlatform};

const CONSOLE_LOG_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_LOG_STDOUT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_LOG_STDERR_BYTES: u64 = 256 * 1024;
const UI_CONFIG_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct ReadPointSizeJob {
    pub(crate) axe: PathBuf,
    pub(crate) udid: String,
}

impl Job for ReadPointSizeJob {
    type Output = Option<(f32, f32)>;

    fn run(self) -> Self::Output {
        let output = Command::new(&self.axe)
            .args(["describe-ui", "--udid", &self.udid])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Option::<(f32, f32)>::from(AccessibilityTree(&output.stdout))
    }
}

#[derive(Clone)]
pub(crate) struct ReadPixelSizeJob {
    pub(crate) axe: PathBuf,
    pub(crate) udid: String,
}

impl Job for ReadPixelSizeJob {
    type Output = Option<(u32, u32)>;

    fn run(self) -> Self::Output {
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
        let bytes = ReadMediaFileJob { path: path.clone() }.run();
        let _ = fs::remove_file(path);
        Option::<(u32, u32)>::from(PngHeader(&bytes.ok()?))
    }
}

#[derive(Clone)]
pub(crate) struct CaptureScreenshotJob {
    pub(crate) axe: PathBuf,
    pub(crate) udid: String,
    pub(crate) path: PathBuf,
}

impl Job for CaptureScreenshotJob {
    type Output = Result<Vec<u8>, String>;

    fn run(self) -> Self::Output {
        let output = Command::new(&self.axe)
            .stdin(Stdio::null())
            .args(["screenshot", "--udid", &self.udid, "--output"])
            .arg(&self.path)
            .output()
            .map_err(|error| format!("could not capture simulator screenshot: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not capture simulator screenshot: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let _ = fs::symlink_metadata(&self.path)
            .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
        ReadMediaFileJob { path: self.path }
            .run()
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
    }
}

#[derive(Clone)]
pub(crate) struct StartRecordingJob {
    pub(crate) udid: String,
    pub(crate) output: PathBuf,
}

impl Job for StartRecordingJob {
    type Output = Result<Child, String>;

    fn run(self) -> Self::Output {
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
}

#[derive(Clone)]
pub(crate) struct StopRecordingJob {
    pub(crate) handle: Arc<Mutex<Option<Child>>>,
    pub(crate) verify_output: Option<PathBuf>,
}

impl Job for StopRecordingJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        let Some(mut child) = self.handle.lock().ok().and_then(|mut guard| guard.take()) else {
            return if self.verify_output.is_some() {
                Err("simulator recording handle already closed".to_string())
            } else {
                Ok(())
            };
        };
        Host::interrupt_child(&child);
        let deadline = Clock::real().now() + Duration::from_secs(5);
        let mut stopped = false;
        while Clock::real().now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() || Host::was_interrupted(status) {
                        stopped = true;
                        break;
                    }
                    return Err(format!("simulator recording exited with {status}"));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(40)),
                Err(error) => {
                    return Err(format!("could not wait for simulator recording: {error}"));
                }
            }
        }
        if !stopped {
            let _ = child.kill();
            let _ = child.wait();
            return Err(
                "simulator recording timed out during stop and was force-killed".to_string(),
            );
        }
        if let Some(path) = self.verify_output {
            let metadata = fs::metadata(&path).map_err(|error| {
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
        }
        Ok(())
    }
}

#[derive(Clone)]
struct BoundedCommandJob {
    program: String,
    args: Vec<String>,
    timeout: Duration,
    max_stdout: u64,
}

impl Job for BoundedCommandJob {
    type Output = Result<(Vec<u8>, Vec<u8>, bool), String>;

    fn run(self) -> Self::Output {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        Host::configure_process_group(&mut command);
        let mut child = command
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
                        Host::kill_process_group(&child);
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = stdout_reader.join();
                        let _ = stderr_reader.join();
                        return Err(format!(
                            "simulator console logs timed out after {}s",
                            timeout.as_secs()
                        ));
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                    Err(error) => {
                        Host::kill_process_group(&child);
                        let _ = child.kill();
                        let _ = child.wait();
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

#[derive(Clone)]
pub(crate) struct ReadConsoleLogsJob {
    pub(crate) udid: String,
    pub(crate) seconds: u32,
    pub(crate) filter: Option<String>,
    pub(crate) limit: usize,
}

impl Job for ReadConsoleLogsJob {
    type Output = Result<Vec<String>, String>;

    fn run(self) -> Self::Output {
        let clamped_secs = self.seconds.clamp(1, 300);
        let (stdout, stderr, ok) = BoundedCommandJob {
            program: "xcrun".to_string(),
            args: vec![
                "simctl".to_string(),
                "spawn".to_string(),
                self.udid,
                "log".to_string(),
                "show".to_string(),
                "--last".to_string(),
                format!("{clamped_secs}s"),
                "--style".to_string(),
                "compact".to_string(),
            ],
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
        let needle = self
            .filter
            .as_deref()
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
        let cap = self.limit.clamp(1, 500);
        if lines.len() > cap {
            let drain = lines.len() - cap;
            lines.drain(..drain);
        }
        Ok(lines)
    }
}

#[derive(Clone)]
pub(crate) struct SetAppearanceJob {
    pub(crate) udid: String,
    pub(crate) appearance: String,
}

impl Job for SetAppearanceJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if !matches!(self.appearance.as_str(), "light" | "dark") {
            return Err(format!("invalid simulator appearance: {}", self.appearance));
        }
        let (_, stderr, ok) = BoundedCommandJob {
            program: "xcrun".to_string(),
            args: vec![
                "simctl".to_string(),
                "ui".to_string(),
                self.udid,
                "appearance".to_string(),
                self.appearance,
            ],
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
}

#[derive(Clone)]
pub(crate) struct SetContentSizeJob {
    pub(crate) udid: String,
    pub(crate) content_size: String,
}

impl Job for SetContentSizeJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        if !matches!(
            self.content_size.as_str(),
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
            return Err(format!(
                "invalid simulator content_size: {}",
                self.content_size
            ));
        }
        let (_, stderr, ok) = BoundedCommandJob {
            program: "xcrun".to_string(),
            args: vec![
                "simctl".to_string(),
                "ui".to_string(),
                self.udid,
                "content_size".to_string(),
                self.content_size,
            ],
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

#[derive(Clone)]
pub(crate) struct ReadMediaFileJob {
    pub(crate) path: PathBuf,
}

impl Job for ReadMediaFileJob {
    type Output = Result<Vec<u8>, String>;

    fn run(self) -> Self::Output {
        vmux_path::BoundedFile::read_regular(&self.path, MAX_MEDIA_READ_BYTES)
            .map_err(|error| format!("could not read {}: {error}", self.path.display()))
    }
}

#[derive(Clone)]
pub(crate) struct WriteMediaFileJob {
    pub(crate) path: PathBuf,
    pub(crate) bytes: Vec<u8>,
}

impl Job for WriteMediaFileJob {
    type Output = Result<(), String>;

    fn run(self) -> Self::Output {
        vmux_path::AtomicFile::write(&self.path, &self.bytes)
            .map_err(|error| format!("could not write {}: {error}", self.path.display()))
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
        assert!(ReadMediaFileJob { path: link }.run().is_err());

        let fifo = dir.join("pipe.bin");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(ReadMediaFileJob { path: fifo }.run().is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_output_times_out_and_caps_stdout() {
        let started = Clock::real().now();
        let err = BoundedCommandJob {
            program: "sh".to_string(),
            args: vec!["-c".to_string(), "sleep 30".to_string()],
            timeout: Duration::from_millis(150),
            max_stdout: 1024,
        }
        .run()
        .unwrap_err();
        assert!(err.contains("timed out"));
        assert!(Clock::real().now().saturating_duration_since(started) < Duration::from_secs(5));

        let (out, _, ok) = BoundedCommandJob {
            program: "sh".to_string(),
            args: vec![
                "-c".to_string(),
                "head -c 4096 /dev/zero | tr '\\0' 'a'".to_string(),
            ],
            timeout: Duration::from_secs(5),
            max_stdout: 512,
        }
        .run()
        .unwrap();
        assert!(ok);
        assert_eq!(out.len(), 512);
    }
}
