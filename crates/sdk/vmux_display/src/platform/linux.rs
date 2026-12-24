use std::fs::{OpenOptions, read_dir};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use super::linux_codec::{
    DrmConnectorRecord, DrmDisplayList, HyprctlMonitorsOutput, SwayOutputs, WlrRandrOutput,
    XrandrOutput,
};
use crate::backend::DisplaySnapshot;
use crate::platform::DisplayPlatform;

const O_NONBLOCK: i32 = 0o4000;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o400_000;
const MAX_SYSFS_BYTES: u64 = 65_536;

struct SysfsText(Option<String>);

impl From<&Path> for SysfsText {
    fn from(path: &Path) -> Self {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(path)
        else {
            return Self(None);
        };
        let mut content = String::new();
        if file
            .take(MAX_SYSFS_BYTES)
            .read_to_string(&mut content)
            .is_ok()
        {
            Self(Some(content))
        } else {
            Self(None)
        }
    }
}

pub(crate) struct Host;

impl DisplayPlatform for Host {
    fn query_displays() -> Vec<DisplaySnapshot> {
        if let Ok(output) = Command::new("wlr-randr").arg("--json").output()
            && output.status.success()
            && let Ok(parsed) =
                WlrRandrOutput::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
            && !parsed.0.is_empty()
        {
            return parsed.0;
        }

        if let Ok(output) = Command::new("hyprctl").args(["monitors", "-j"]).output()
            && output.status.success()
            && let Ok(parsed) =
                HyprctlMonitorsOutput::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
            && !parsed.0.is_empty()
        {
            return parsed.0;
        }

        if let Ok(output) = Command::new("swaymsg").args(["-t", "get_outputs"]).output()
            && output.status.success()
            && let Ok(parsed) =
                SwayOutputs::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
            && !parsed.0.is_empty()
        {
            return parsed.0;
        }

        if let Ok(output) = Command::new("xrandr").arg("--query").output()
            && output.status.success()
        {
            let parsed = XrandrOutput::from(String::from_utf8_lossy(&output.stdout).as_ref());
            if !parsed.0.is_empty() {
                return parsed.0;
            }
        }

        let drm_dir = Path::new("/sys/class/drm");
        let Ok(entries) = read_dir(drm_dir) else {
            return Vec::new();
        };
        let mut records = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.contains('-') {
                continue;
            }
            let path = entry.path();
            let Some(status) = SysfsText::from(path.join("status").as_path()).0 else {
                continue;
            };
            let enabled = SysfsText::from(path.join("enabled").as_path()).0;
            let modes = SysfsText::from(path.join("modes").as_path())
                .0
                .unwrap_or_default();
            records.push(DrmConnectorRecord {
                connector: name,
                status,
                enabled,
                modes,
            });
        }
        records.sort_by(|left, right| left.connector.cmp(&right.connector));
        DrmDisplayList::from(records.as_slice()).0
    }
}
