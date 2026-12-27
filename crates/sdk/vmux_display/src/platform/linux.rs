use std::fs::{OpenOptions, read_dir};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageWriter, Res, on_message};

use super::linux_codec::{
    DrmConnectorRecord, DrmDisplayList, HyprctlMonitorsOutput, SwayOutputs, WlrRandrOutput,
    XrandrOutput,
};
use crate::backend::DisplayBackend;
use crate::components::RefreshDisplaysRequest;
use crate::{DisplaySnapshotsSampled, DisplayStage};

const O_NONBLOCK: i32 = 0o4000;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o400_000;
const MAX_SYSFS_BYTES: u64 = 65_536;

pub(crate) struct PlatformDisplayPlugin;

impl Plugin for PlatformDisplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, sample_native.in_set(DisplayStage::Sample))
            .add_systems(
                Update,
                sample_native
                    .in_set(DisplayStage::Sample)
                    .run_if(on_message::<RefreshDisplaysRequest>),
            );
    }
}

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

fn sample_native(
    backend: Res<DisplayBackend>,
    mut sampled: MessageWriter<DisplaySnapshotsSampled>,
) {
    if !matches!(backend.as_ref(), DisplayBackend::Native) {
        return;
    }
    if let Ok(output) = Command::new("wlr-randr").arg("--json").output()
        && output.status.success()
        && let Ok(parsed) =
            WlrRandrOutput::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
        && !parsed.0.is_empty()
    {
        sampled.write(DisplaySnapshotsSampled(parsed.0));
        return;
    }

    if let Ok(output) = Command::new("hyprctl").args(["monitors", "-j"]).output()
        && output.status.success()
        && let Ok(parsed) =
            HyprctlMonitorsOutput::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
        && !parsed.0.is_empty()
    {
        sampled.write(DisplaySnapshotsSampled(parsed.0));
        return;
    }

    if let Ok(output) = Command::new("swaymsg").args(["-t", "get_outputs"]).output()
        && output.status.success()
        && let Ok(parsed) = SwayOutputs::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
        && !parsed.0.is_empty()
    {
        sampled.write(DisplaySnapshotsSampled(parsed.0));
        return;
    }

    if let Ok(output) = Command::new("xrandr").arg("--query").output()
        && output.status.success()
    {
        let parsed = XrandrOutput::from(String::from_utf8_lossy(&output.stdout).as_ref());
        if !parsed.0.is_empty() {
            sampled.write(DisplaySnapshotsSampled(parsed.0));
            return;
        }
    }

    let drm_dir = Path::new("/sys/class/drm");
    let Ok(entries) = read_dir(drm_dir) else {
        sampled.write(DisplaySnapshotsSampled(Vec::new()));
        return;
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
    sampled.write(DisplaySnapshotsSampled(
        DrmDisplayList::from(records.as_slice()).0,
    ));
}
