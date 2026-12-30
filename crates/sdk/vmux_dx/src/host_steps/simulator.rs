use std::error::Error;
use std::ffi::OsStr;

use crate::Result;
use crate::environment::Environment;
use crate::native::{Native, NativeOutput, NativeRun};
use crate::repository::Checkout;

pub(super) struct Simulator {
    native: Native,
}

impl From<(&Checkout, Environment)> for Simulator {
    fn from((checkout, environment): (&Checkout, Environment)) -> Self {
        Self {
            native: Native::from((checkout, environment)),
        }
    }
}

impl TryFrom<Simulator> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(simulator: Simulator) -> Result<Self> {
        let payload = NativeOutput::try_from((
            &simulator.native,
            OsStr::new("xcrun"),
            [
                OsStr::new("simctl"),
                OsStr::new("list"),
                OsStr::new("devices"),
                OsStr::new("available"),
                OsStr::new("-j"),
            ]
            .as_slice(),
        ))?
        .0;
        let data: serde_json::Value = serde_json::from_slice(&payload)?;
        let runtimes = data
            .get("devices")
            .and_then(serde_json::Value::as_object)
            .ok_or("Missing simulator devices")?;
        let mut available = None;
        for devices in runtimes.values().rev() {
            for device in devices.as_array().ok_or("Invalid simulator device list")? {
                if !device
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|name| name.starts_with("iPhone"))
                {
                    continue;
                }
                if device.get("state").and_then(serde_json::Value::as_str) == Some("Booted") {
                    return Ok(());
                }
                if available.is_none()
                    && device
                        .get("isAvailable")
                        .and_then(serde_json::Value::as_bool)
                        != Some(false)
                {
                    available = device
                        .get("udid")
                        .and_then(serde_json::Value::as_str)
                        .map(String::from);
                }
            }
        }
        let device = available.ok_or("No iPhone simulator is available; install one in Xcode")?;
        NativeRun::try_from((
            &simulator.native,
            OsStr::new("xcrun"),
            [
                OsStr::new("simctl"),
                OsStr::new("boot"),
                OsStr::new(&device),
            ]
            .as_slice(),
        ))?;
        NativeRun::try_from((
            &simulator.native,
            OsStr::new("xcrun"),
            [
                OsStr::new("simctl"),
                OsStr::new("bootstatus"),
                OsStr::new(&device),
                OsStr::new("-b"),
            ]
            .as_slice(),
        ))?;
        NativeRun::try_from((
            &simulator.native,
            OsStr::new("open"),
            [
                OsStr::new("-a"),
                OsStr::new("Simulator"),
                OsStr::new("--args"),
                OsStr::new("-CurrentDeviceUDID"),
                OsStr::new(&device),
            ]
            .as_slice(),
        ))
        .map(|_| ())
    }
}
