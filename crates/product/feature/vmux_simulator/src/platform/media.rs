use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use vmux_ecs::time::Clock;

use crate::host::{AccessibilityTree, Axe, PngHeader, SimulatorDevice};

use super::SimulatorPlatform;

pub(crate) trait SimulatorMediaPlatform: SimulatorPlatform {
    const CONSOLE_LOG_TIMEOUT: Duration = Duration::from_secs(20);
    const MAX_LOG_STDOUT_BYTES: u64 = 8 * 1024 * 1024;
    const MAX_LOG_STDERR_BYTES: u64 = 256 * 1024;
    const UI_CONFIG_TIMEOUT: Duration = Duration::from_secs(15);
    const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

    fn point_size(device: &SimulatorDevice, axe: &Axe) -> Option<(f32, f32)> {
        let output = Command::new(&axe.path)
            .args(["describe-ui", "--udid", &device.udid])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Option::<(f32, f32)>::from(AccessibilityTree(&output.stdout))
    }

    fn pixel_size(device: &SimulatorDevice, axe: &Axe) -> Option<(u32, u32)> {
        let path = std::env::temp_dir().join(format!(
            "vmux-simulator-{}-{}.png",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let mut status = None;
        for attempt in 0..5 {
            match Command::new(&axe.path)
                .args(["screenshot", "--udid", &device.udid, "--output"])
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
        let bytes = Self::read_bytes(&path);
        let _ = fs::remove_file(path);
        Option::<(u32, u32)>::from(PngHeader(&bytes.ok()?))
    }

    fn screenshot(device: &SimulatorDevice, axe: &Axe, path: &Path) -> Result<Vec<u8>, String> {
        let output = Command::new(&axe.path)
            .stdin(Stdio::null())
            .args(["screenshot", "--udid", &device.udid, "--output"])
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
        Self::read_bytes(path)
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
    }

    fn start_recording(udid: &str, output: &Path) -> Result<Child, String> {
        let raw = output.to_string_lossy();
        if raw.is_empty() || raw.starts_with('-') {
            return Err("invalid simulator recording output path".to_string());
        }
        if let Some(parent) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create recording directory: {error}"))?;
        }
        Command::new("xcrun")
            .args([
                "simctl",
                "io",
                udid,
                "recordVideo",
                "--codec=h264",
                "--force",
                "--",
            ])
            .arg(output)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("could not start simulator video recording: {error}"))
    }

    fn stop_recording(child: &mut Child) -> Result<(), String> {
        Self::interrupt_child(child);
        let deadline = Clock::real().now() + Duration::from_secs(5);
        while Clock::real().now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() || Self::was_interrupted(status) {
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

    fn verify_output(path: &Path) -> Result<(), String> {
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

    fn kill_process_group_child(child: &mut Child) {
        Self::kill_process_group(child);
        let _ = child.kill();
        let _ = child.wait();
    }

    fn run_bounded_output(
        mut command: Command,
        timeout: Duration,
        max_stdout: u64,
    ) -> Result<(Vec<u8>, Vec<u8>, bool), String> {
        Self::configure_process_group(&mut command);
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not read simulator console logs: {error}"))?;
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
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
                    let _ = (&mut pipe)
                        .take(Self::MAX_LOG_STDERR_BYTES)
                        .read_to_end(&mut buf);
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

    fn read_console_logs(
        udid: &str,
        seconds: u32,
        filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, String> {
        let clamped_secs = seconds.clamp(1, 300);
        let mut command = Command::new("xcrun");
        command.args([
            "simctl",
            "spawn",
            udid,
            "log",
            "show",
            "--last",
            &format!("{clamped_secs}s"),
            "--style",
            "compact",
        ]);
        let (stdout, stderr, ok) = Self::run_bounded_output(
            command,
            Self::CONSOLE_LOG_TIMEOUT,
            Self::MAX_LOG_STDOUT_BYTES,
        )?;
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

    fn set_appearance(udid: &str, appearance: &str) -> Result<(), String> {
        if !matches!(appearance, "light" | "dark") {
            return Err(format!("invalid simulator appearance: {appearance}"));
        }
        let mut command = Command::new("xcrun");
        command.args(["simctl", "ui", udid, "appearance", appearance]);
        let (_, stderr, ok) =
            Self::run_bounded_output(command, Self::UI_CONFIG_TIMEOUT, Self::MAX_LOG_STDERR_BYTES)
                .map_err(|error| format!("could not set simulator appearance: {error}"))?;
        if !ok {
            return Err(format!(
                "could not set simulator appearance: {}",
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        Ok(())
    }

    fn set_content_size(udid: &str, content_size: &str) -> Result<(), String> {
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
        command.args(["simctl", "ui", udid, "content_size", content_size]);
        let (_, stderr, ok) =
            Self::run_bounded_output(command, Self::UI_CONFIG_TIMEOUT, Self::MAX_LOG_STDERR_BYTES)
                .map_err(|error| format!("could not set simulator content_size: {error}"))?;
        if !ok {
            return Err(format!(
                "could not set simulator content_size: {}",
                String::from_utf8_lossy(&stderr).trim()
            ));
        }
        Ok(())
    }

    fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
        vmux_path::BoundedFile::read_regular(path, Self::MAX_MEDIA_READ_BYTES)
            .map_err(|error| format!("could not read {}: {error}", path.display()))
    }

    fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
        vmux_path::AtomicFile::write(path, bytes)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::Host;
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
        assert!(Host::read_bytes(&link).is_err());

        let fifo = dir.join("pipe.bin");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Host::read_bytes(&fifo).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bounded_output_times_out_and_caps_stdout() {
        let mut slow = Command::new("sh");
        slow.args(["-c", "sleep 30"]);
        let started = Clock::real().now();
        let err = Host::run_bounded_output(slow, Duration::from_millis(150), 1024).unwrap_err();
        assert!(err.contains("timed out"));
        assert!(Clock::real().now().saturating_duration_since(started) < Duration::from_secs(5));

        let mut noisy = Command::new("sh");
        noisy.args(["-c", "head -c 4096 /dev/zero | tr '\\0' 'a'"]);
        let (out, _, ok) = Host::run_bounded_output(noisy, Duration::from_secs(5), 512).unwrap();
        assert!(ok);
        assert_eq!(out.len(), 512);
    }
}
