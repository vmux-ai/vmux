use std::fs::{OpenOptions, read_dir};
use std::io::Read;
use std::os::fd::OwnedFd;
use std::path::Path;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;

use crate::power::{
    MockPowerBackend, PowerSet, PowerSource, PowerState, PowerStateUpdated,
    RefreshPowerStateRequest, SleepAssertionGuard, SleepBlocker,
};

pub(crate) struct PlatformPowerPlugin;

impl Plugin for PlatformPowerPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_insert_blocker)
            .add_systems(
                Startup,
                (sample_state.pipe(apply_state), acquire_initial_blockers)
                    .run_if(not(resource_exists::<MockPowerBackend>)),
            )
            .add_systems(
                Update,
                sample_state
                    .pipe(apply_state)
                    .run_if(not(resource_exists::<MockPowerBackend>))
                    .run_if(on_message::<RefreshPowerStateRequest>)
                    .in_set(PowerSet::Poll),
            );
    }
}

#[derive(Debug)]
pub(crate) struct NativeAssertionGuard {
    fd: Option<OwnedFd>,
}

impl Drop for NativeAssertionGuard {
    fn drop(&mut self) {
        let _ = self.fd.take();
    }
}

fn on_insert_blocker(
    trigger: On<Insert<SleepBlocker>>,
    blockers: Query<&SleepBlocker>,
    mock: Option<Res<MockPowerBackend>>,
    mut commands: Commands,
) {
    if mock.is_some() {
        return;
    }
    let entity = trigger.entity;
    if blockers.contains(entity) {
        commands
            .entity(entity)
            .try_insert(SleepAssertionGuard::from(NativeAssertionGuard { fd: None }));
    }
}

fn acquire_initial_blockers(
    mut commands: Commands,
    blockers: Populated<Entity, (With<SleepBlocker>, Without<SleepAssertionGuard>)>,
) {
    for entity in &blockers {
        commands
            .entity(entity)
            .insert(SleepAssertionGuard::from(NativeAssertionGuard { fd: None }));
    }
}

fn sample_state() -> PowerState {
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
    if let Ok(entries) = read_dir(Path::new("/sys/class/power_supply")) {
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
    let low_power_mode = read_trimmed(Path::new("/sys/firmware/acpi/platform_profile")).as_deref()
        == Some("low-power");
    PowerState {
        source,
        battery_percent,
        charging,
        low_power_mode,
    }
}

fn apply_state(
    In(next): In<PowerState>,
    mut state: ResMut<PowerState>,
    mut updated: MessageWriter<PowerStateUpdated>,
) {
    if next != *state {
        let previous = state.clone();
        *state = next.clone();
        updated.write(PowerStateUpdated {
            previous,
            current: next,
        });
    }
}
