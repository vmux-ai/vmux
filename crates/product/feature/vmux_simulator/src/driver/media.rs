use std::fs;
#[cfg(unix)]
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub(crate) struct SimulatorMediaDriver;

impl SimulatorMediaDriver {
    pub(crate) fn start_recording(udid: &str, output: &Path) -> Result<Child, String> {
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

    pub(crate) fn stop_recording(child: &mut Child) -> Result<(), String> {
        #[cfg(unix)]
        {
            let pid = child.id() as libc::pid_t;
            let _ = unsafe { libc::kill(pid, libc::SIGINT) };
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match child.try_wait() {
                Ok(Some(status)) => {
                    #[cfg(unix)]
                    let interrupted = status.signal() == Some(libc::SIGINT);
                    #[cfg(not(unix))]
                    let interrupted = false;
                    if status.success() || interrupted {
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

    pub(crate) fn read_console_logs(
        udid: &str,
        seconds: u32,
        filter: Option<&str>,
        limit: usize,
    ) -> Result<Vec<String>, String> {
        let clamped_secs = seconds.clamp(1, 300);
        let output = Command::new("xcrun")
            .args([
                "simctl",
                "spawn",
                udid,
                "log",
                "show",
                "--last",
                &format!("{clamped_secs}s"),
                "--style",
                "compact",
            ])
            .output()
            .map_err(|error| format!("could not read simulator console logs: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "simulator console logs failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let needle = filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_ascii_lowercase);
        let mut lines: Vec<String> = String::from_utf8_lossy(&output.stdout)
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

    pub(crate) fn set_appearance(udid: &str, appearance: &str) -> Result<(), String> {
        if !matches!(appearance, "light" | "dark") {
            return Err(format!("invalid simulator appearance: {appearance}"));
        }
        let output = Command::new("xcrun")
            .args(["simctl", "ui", udid, "appearance", appearance])
            .output()
            .map_err(|error| format!("could not set simulator appearance: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not set simulator appearance: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    pub(crate) fn set_content_size(udid: &str, content_size: &str) -> Result<(), String> {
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
        let output = Command::new("xcrun")
            .args(["simctl", "ui", udid, "content_size", content_size])
            .output()
            .map_err(|error| format!("could not set simulator content_size: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not set simulator content_size: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    const MAX_MEDIA_READ_BYTES: u64 = 32 * 1024 * 1024;

    pub(crate) fn read_bytes(path: &Path) -> Result<Vec<u8>, String> {
        let pre = fs::symlink_metadata(path)
            .map_err(|error| format!("could not stat {}: {error}", path.display()))?;
        if !pre.file_type().is_file() {
            return Err(format!(
                "could not read {}: not a regular file",
                path.display()
            ));
        }
        let file = fs::File::open(path)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        let meta = file
            .metadata()
            .map_err(|error| format!("could not stat {}: {error}", path.display()))?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_MEDIA_READ_BYTES {
            return Err(format!(
                "could not read {}: file exceeds size limit",
                path.display()
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, Self::MAX_MEDIA_READ_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if bytes.len() as u64 > Self::MAX_MEDIA_READ_BYTES {
            return Err(format!(
                "could not read {}: file exceeds size limit",
                path.display()
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| {
                format!("could not create directory {}: {error}", parent.display())
            })?;
        }
        vmux_path::AtomicFile::write(path, bytes)
            .map_err(|error| format!("could not write {}: {error}", path.display()))
    }
}
