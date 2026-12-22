use std::fs::OpenOptions;
use std::io::Read;
use std::os::fd::OwnedFd;
use std::path::Path;

use super::PowerPlatform;
use crate::{PowerSource, PowerState, SleepBlockKind};

#[derive(Debug)]
pub(crate) struct NativeAssertionGuard {
    fd: Option<OwnedFd>,
}

impl Drop for NativeAssertionGuard {
    fn drop(&mut self) {
        let _ = self.fd.take();
    }
}

pub(crate) struct Platform;

impl PowerPlatform for Platform {
    fn acquire_assertion(
        kind: SleepBlockKind,
        reason: &str,
    ) -> Result<NativeAssertionGuard, String> {
        let _ = (kind, reason);
        Ok(NativeAssertionGuard { fd: None })
    }

    fn read_state() -> PowerState {
        let read_trimmed = |path: &Path| -> Option<String> {
            let file = OpenOptions::new().read(true).open(path).ok()?;
            let mut text = String::new();
            file.take(256).read_to_string(&mut text).ok()?;
            Some(text.trim().to_string())
        };
        let mut mains_online = false;
        let mut has_battery = false;
        let mut battery_percent = None;
        let mut charging = false;
        if let Ok(entries) = std::fs::read_dir(Path::new("/sys/class/power_supply")) {
            for entry in entries.flatten() {
                let base = entry.path();
                let Some(kind) = read_trimmed(&base.join("type")) else {
                    continue;
                };
                match kind.as_str() {
                    "Mains" => {
                        if read_trimmed(&base.join("online")).as_deref() == Some("1") {
                            mains_online = true;
                        }
                    }
                    "Battery" => {
                        has_battery = true;
                        if battery_percent.is_none()
                            && let Some(raw) = read_trimmed(&base.join("capacity"))
                            && let Ok(parsed) = raw.parse::<u8>()
                        {
                            battery_percent = Some(parsed.min(100));
                        }
                        if read_trimmed(&base.join("status")).as_deref() == Some("Charging") {
                            charging = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        let source = if mains_online {
            PowerSource::Ac
        } else if has_battery {
            PowerSource::Battery
        } else {
            PowerSource::Unknown
        };
        let low_power_mode = read_trimmed(Path::new("/sys/firmware/acpi/platform_profile"))
            .as_deref()
            == Some("low-power");
        PowerState {
            source,
            battery_percent,
            charging,
            low_power_mode,
        }
    }
}
