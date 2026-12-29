use std::env;
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

use crate::platform::ProcessGroupConfigured;

pub(crate) struct SimctlProcess<'a>(pub(crate) &'a Path);

impl SimctlProcess<'_> {
    pub(crate) fn list_booted(&self) -> Result<Output, String> {
        Command::new(self.0)
            .args(["simctl", "list", "devices", "booted", "-j"])
            .output()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn list_available(&self) -> Result<Output, String> {
        Command::new(self.0)
            .args(["simctl", "list", "devices", "available", "-j"])
            .output()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn boot(&self, udid: &str) -> Result<Output, String> {
        Command::new(self.0)
            .args(["simctl", "boot", udid])
            .output()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn bootstatus(&self, udid: &str) -> Result<Output, String> {
        Command::new(self.0)
            .args(["simctl", "bootstatus", udid, "-b"])
            .output()
            .map_err(|error| error.to_string())
    }

    pub(crate) fn start_recording(&self, udid: &str, path: &Path) -> Result<Child, String> {
        let raw = path.to_string_lossy();
        if raw.is_empty() || raw.starts_with('-') {
            return Err("invalid simulator recording output path".to_string());
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create recording directory: {error}"))?;
        }
        Command::new(self.0)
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

impl RecordingOutput<'_> {
    pub(crate) fn verify_non_empty(&self) -> Result<(), String> {
        let metadata = fs::metadata(self.0).map_err(|error| {
            format!(
                "simulator recording output missing at {}: {error}",
                self.0.display()
            )
        })?;
        if metadata.len() == 0 {
            return Err(format!(
                "simulator recording output is empty at {}",
                self.0.display()
            ));
        }
        Ok(())
    }
}

pub(crate) struct BoundedProcess<'a> {
    pub(crate) program: &'a str,
    pub(crate) args: &'a [String],
}

impl BoundedProcess<'_> {
    pub(crate) fn spawn_piped(&self) -> Result<Child, String> {
        let mut command = Command::new(self.program);
        command.args(self.args);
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

impl KeyboardHelperProcess<'_> {
    pub(crate) fn run(&self) -> Result<(), String> {
        let executable =
            env::current_exe().map_err(|error| format!("could not locate Vmux: {error}"))?;
        let output = Command::new(executable)
            .arg("--vmux-core-simulator-keyboard")
            .arg(self.udid)
            .arg(if self.enabled { "enabled" } else { "disabled" })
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
