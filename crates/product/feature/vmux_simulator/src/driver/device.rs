use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::host::{AccessibilityTree, Axe, PngHeader, SimulatorDevice};

pub(crate) struct SimulatorDeviceDriver;

impl SimulatorDeviceDriver {
    pub(crate) fn point_size(device: &SimulatorDevice, axe: &Axe) -> Option<(f32, f32)> {
        let output = Command::new(&axe.path)
            .args(["describe-ui", "--udid", &device.udid])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Option::<(f32, f32)>::from(AccessibilityTree(&output.stdout))
    }

    pub(crate) fn pixel_size(device: &SimulatorDevice, axe: &Axe) -> Option<(u32, u32)> {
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
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => return None,
            }
        }
        let status = status?;
        if !status.success() {
            let _ = fs::remove_file(path);
            return None;
        }
        let bytes = super::media::SimulatorMediaDriver::read_bytes(&path);
        let _ = fs::remove_file(path);
        Option::<(u32, u32)>::from(PngHeader(&bytes.ok()?))
    }

    pub(crate) fn screenshot(
        device: &SimulatorDevice,
        axe: &Axe,
        path: &Path,
    ) -> Result<Vec<u8>, String> {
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
        super::media::SimulatorMediaDriver::read_bytes(path)
            .map_err(|error| format!("could not read simulator screenshot: {error}"))
    }
}
