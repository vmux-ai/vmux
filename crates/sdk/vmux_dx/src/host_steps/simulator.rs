use std::ffi::OsStr;

use crate::Result;
use crate::environment::Environment;
use crate::native::{Native, NativeCommand};
use crate::repository::Checkout;

pub(super) struct Simulator {
    command: NativeCommand,
}

impl Simulator {
    pub(super) fn new(checkout: &Checkout, environment: Environment) -> Self {
        Self {
            command: NativeCommand(Native::new(checkout, environment)),
        }
    }

    pub(super) fn prepare(&self) -> Result<()> {
        let payload = self.command.output(
            "xcrun",
            &[
                OsStr::new("simctl"),
                OsStr::new("list"),
                OsStr::new("devices"),
                OsStr::new("available"),
                OsStr::new("-j"),
            ],
        )?;
        let Some(device) = Self::select_device(&payload)? else {
            return Ok(());
        };
        self.command.run(
            "xcrun",
            &[
                OsStr::new("simctl"),
                OsStr::new("boot"),
                OsStr::new(&device),
            ],
        )?;
        self.command.run(
            "xcrun",
            &[
                OsStr::new("simctl"),
                OsStr::new("bootstatus"),
                OsStr::new(&device),
                OsStr::new("-b"),
            ],
        )?;
        self.command.run(
            "open",
            &[
                OsStr::new("-a"),
                OsStr::new("Simulator"),
                OsStr::new("--args"),
                OsStr::new("-CurrentDeviceUDID"),
                OsStr::new(&device),
            ],
        )
    }

    fn select_device(payload: &[u8]) -> Result<Option<String>> {
        let data: serde_json::Value = serde_json::from_slice(payload)?;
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
                    return Ok(None);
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
        Ok(Some(device))
    }
}
