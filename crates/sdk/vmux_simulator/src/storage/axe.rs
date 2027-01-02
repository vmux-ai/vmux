use std::fs;
use std::io;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

pub(crate) struct AxeProcess<'a>(pub(crate) &'a Path);

impl TryFrom<AxeProcess<'_>> for Output {
    type Error = String;

    fn try_from(process: AxeProcess<'_>) -> Result<Self, Self::Error> {
        Command::new(process.0)
            .arg("--version")
            .output()
            .map_err(|error| error.to_string())
    }
}

pub(crate) type AxeDescribeUiFn<'a> = Box<dyn Fn(&str) -> Option<Vec<u8>> + 'a>;

impl<'a> From<AxeProcess<'a>> for AxeDescribeUiFn<'a> {
    fn from(process: AxeProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |udid| {
            let output = Command::new(path)
                .args(["describe-ui", "--udid", udid])
                .output()
                .ok()?;
            output.status.success().then_some(output.stdout)
        })
    }
}

pub(crate) type AxeKeyComboFn<'a> = Box<dyn Fn(&str, u8) -> Result<(), String> + 'a>;

impl<'a> From<AxeProcess<'a>> for AxeKeyComboFn<'a> {
    fn from(process: AxeProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |udid, key| {
            let output = Command::new(path)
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
        })
    }
}

pub(crate) type AxeRunBatchFn<'a> = Box<dyn Fn(&str, &[String]) -> Result<(), String> + 'a>;

impl<'a> From<AxeProcess<'a>> for AxeRunBatchFn<'a> {
    fn from(process: AxeProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |udid, steps| {
            let mut command = Command::new(path);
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
        })
    }
}

pub(crate) type AxeSpawnStreamFn<'a> =
    Box<dyn Fn(&str, &str) -> io::Result<(Child, ChildStdout)> + 'a>;

impl<'a> From<AxeProcess<'a>> for AxeSpawnStreamFn<'a> {
    fn from(process: AxeProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |udid, scale| {
            let mut child = Command::new(path)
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
        })
    }
}

pub(crate) struct AxeScreenshot<'a> {
    pub(crate) axe: &'a Path,
    pub(crate) udid: &'a str,
    pub(crate) output: &'a Path,
    pub(crate) max_bytes: u64,
    pub(crate) remove_after: bool,
}

impl From<AxeScreenshot<'_>> for Result<Vec<u8>, String> {
    fn from(screenshot: AxeScreenshot<'_>) -> Self {
        let output = Command::new(screenshot.axe)
            .stdin(Stdio::null())
            .args(["screenshot", "--udid", screenshot.udid, "--output"])
            .arg(screenshot.output)
            .output()
            .map_err(|error| format!("could not capture simulator screenshot: {error}"));
        let captured = output.and_then(|output| {
            if !output.status.success() {
                return Err(format!(
                    "could not capture simulator screenshot: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
            let _ = fs::symlink_metadata(screenshot.output)
                .map_err(|error| format!("could not read simulator screenshot: {error}"))?;
            Vec::<u8>::try_from(vmux_path::BoundedRegular(
                screenshot.output,
                screenshot.max_bytes,
            ))
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
        });
        if screenshot.remove_after {
            let _ = fs::remove_file(screenshot.output);
        }
        captured
    }
}

impl From<AxeScreenshot<'_>> for Option<Vec<u8>> {
    fn from(screenshot: AxeScreenshot<'_>) -> Self {
        let mut status = None;
        for attempt in 0..5 {
            match Command::new(screenshot.axe)
                .args(["screenshot", "--udid", screenshot.udid, "--output"])
                .arg(screenshot.output)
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
            let _ = fs::remove_file(screenshot.output);
            return None;
        }
        let bytes = Vec::<u8>::try_from(vmux_path::BoundedRegular(
            screenshot.output,
            screenshot.max_bytes,
        ));
        let _ = fs::remove_file(screenshot.output);
        bytes.ok()
    }
}
