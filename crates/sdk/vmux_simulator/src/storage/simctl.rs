use std::env;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use crate::platform::ProcessGroupConfigured;

pub(crate) struct SimctlProcess<'a>(pub(crate) &'a Path);

pub(crate) type SimctlListFn<'a> = Box<dyn Fn(&str) -> Result<Output, String> + 'a>;

impl<'a> From<SimctlProcess<'a>> for SimctlListFn<'a> {
    fn from(process: SimctlProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |filter| {
            Command::new(path)
                .args(["simctl", "list", "devices", filter, "-j"])
                .output()
                .map_err(|error| error.to_string())
        })
    }
}

pub(crate) type SimctlBootFn<'a> = Box<dyn Fn(&str, bool) -> Result<Output, String> + 'a>;

impl<'a> From<SimctlProcess<'a>> for SimctlBootFn<'a> {
    fn from(process: SimctlProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |udid, wait_ready| {
            let mut command = Command::new(path);
            if wait_ready {
                command.args(["simctl", "bootstatus", udid, "-b"]);
            } else {
                command.args(["simctl", "boot", udid]);
            }
            command.output().map_err(|error| error.to_string())
        })
    }
}

pub(crate) type SimctlStartRecordingFn<'a> = Box<dyn Fn(&str, &Path) -> Result<Child, String> + 'a>;

impl<'a> From<SimctlProcess<'a>> for SimctlStartRecordingFn<'a> {
    fn from(process: SimctlProcess<'a>) -> Self {
        let bin = process.0;
        Box::new(move |udid, path| {
            let raw = path.to_string_lossy();
            if raw.is_empty() || raw.starts_with('-') {
                return Err("invalid simulator recording output path".to_string());
            }
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(parent)
                    .map_err(|error| format!("could not create recording directory: {error}"))?;
            }
            Command::new(bin)
                .args([
                    "simctl",
                    "io",
                    udid,
                    "recordVideo",
                    "--codec=h264",
                    "--force",
                    "--",
                ])
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| format!("could not start simulator video recording: {error}"))
        })
    }
}

pub(crate) type SimctlPbsyncFn<'a> = Box<dyn Fn(&str, &str) -> Result<(), String> + 'a>;

impl<'a> From<SimctlProcess<'a>> for SimctlPbsyncFn<'a> {
    fn from(process: SimctlProcess<'a>) -> Self {
        let path = process.0;
        Box::new(move |source, destination| {
            let output = Command::new(path)
                .args(["simctl", "pbsync", source, destination])
                .stdin(Stdio::null())
                .output()
                .map_err(|error| format!("could not sync simulator clipboard: {error}"))?;
            if output.status.success() {
                return Ok(());
            }
            Err(format!(
                "could not sync simulator clipboard: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        })
    }
}

pub(crate) struct RecordingOutput<'a>(pub(crate) &'a Path);

impl From<RecordingOutput<'_>> for Result<(), String> {
    fn from(recording: RecordingOutput<'_>) -> Self {
        let metadata = fs::metadata(recording.0).map_err(|error| {
            format!(
                "simulator recording output missing at {}: {error}",
                recording.0.display()
            )
        })?;
        if metadata.len() == 0 {
            return Err(format!(
                "simulator recording output is empty at {}",
                recording.0.display()
            ));
        }
        Ok(())
    }
}

pub(crate) struct BoundedProcess<'a> {
    pub(crate) program: &'a str,
    pub(crate) args: &'a [String],
}

impl TryFrom<BoundedProcess<'_>> for Child {
    type Error = String;

    fn try_from(process: BoundedProcess<'_>) -> Result<Self, Self::Error> {
        let mut command = Command::new(process.program);
        command.args(process.args);
        let _ = ProcessGroupConfigured::from(&mut command);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not read simulator console logs: {error}"))
    }
}

pub(crate) struct KeyboardHelperProcess<'a> {
    pub(crate) udid: &'a str,
    pub(crate) enabled: bool,
}

impl From<KeyboardHelperProcess<'_>> for Result<(), String> {
    fn from(process: KeyboardHelperProcess<'_>) -> Self {
        let executable =
            env::current_exe().map_err(|error| format!("could not locate Vmux: {error}"))?;
        let output = Command::new(executable)
            .arg("--vmux-core-simulator-keyboard")
            .arg(process.udid)
            .arg(if process.enabled {
                "enabled"
            } else {
                "disabled"
            })
            .output()
            .map_err(|error| format!("could not start CoreSimulator keyboard helper: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if error.is_empty() {
            return Err(format!(
                "CoreSimulator keyboard helper exited with {}",
                output.status
            ));
        }
        Err(error)
    }
}
