use super::attachment::Attempt;
use super::{
    ActiveSimulatorView, SimulatorDevice, SimulatorInputSet, SimulatorSoftwareKeyboardRequest,
};
use crate::platform::{Host, SimulatorPlatform};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use std::collections::VecDeque;
use std::io::Write;
use std::process::Command;
use vmux_ecs::{JobWake, TaskPoll};

pub(super) struct CoreSimulatorPlugin;

impl Plugin for CoreSimulatorPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(clear_hardware_keyboard).add_systems(
            PostUpdate,
            (
                initialize_hardware_keyboard.run_if(any_with_component::<SimulatorDevice>),
                ApplyDeferred,
                update_hardware_keyboard.run_if(any_with_component::<HardwareKeyboardState>),
            )
                .chain()
                .in_set(SimulatorInputSet),
        );
    }
}

pub(super) struct CoreSimulatorKeyboardHelper {
    udid: String,
    enabled: bool,
}

impl CoreSimulatorKeyboardHelper {
    pub(super) fn exit_if_requested() {
        if !Host::supports_core_simulator() {
            return;
        }
        let Some(request) = Self::from_args() else {
            return;
        };
        let result =
            request.and_then(|helper| Host::set_hardware_keyboard(&helper.udid, helper.enabled));
        match result {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                let _ = writeln!(std::io::stderr(), "{error}");
                std::process::exit(1);
            }
        }
    }

    fn request(&self) -> Result<(), String> {
        let executable =
            std::env::current_exe().map_err(|error| format!("could not locate Vmux: {error}"))?;
        let output = Command::new(executable)
            .arg("--vmux-core-simulator-keyboard")
            .arg(&self.udid)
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

    fn from_args() -> Option<Result<Self, String>> {
        let mut arguments = std::env::args().skip(1);
        if arguments.next().as_deref() != Some("--vmux-core-simulator-keyboard") {
            return None;
        }
        let Some(udid) = arguments.next() else {
            return Some(Err(
                "CoreSimulator keyboard helper requires a device".to_string()
            ));
        };
        let enabled = match arguments.next().as_deref() {
            Some("enabled") => true,
            Some("disabled") => false,
            _ => {
                return Some(Err(
                    "CoreSimulator keyboard helper requires a keyboard state".to_string(),
                ));
            }
        };
        if arguments.next().is_some() {
            return Some(Err(
                "CoreSimulator keyboard helper received unexpected arguments".to_string(),
            ));
        }
        Some(Ok(Self { udid, enabled }))
    }
}

#[derive(Component, Default)]
struct HardwareKeyboardState {
    enabled: bool,
    requested: VecDeque<bool>,
    pending: Option<HardwareKeyboardTask>,
}

struct HardwareKeyboardTask {
    enabled: bool,
    task: Task<Result<(), String>>,
}

fn clear_hardware_keyboard(trigger: On<Remove<SimulatorDevice>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<HardwareKeyboardState>();
}

#[allow(clippy::type_complexity)]
fn initialize_hardware_keyboard(
    devices: Query<Entity, (Added<SimulatorDevice>, Without<Attempt>)>,
    mut commands: Commands,
) {
    for entity in &devices {
        commands
            .entity(entity)
            .insert(HardwareKeyboardState::disabling());
    }
}

fn update_hardware_keyboard(
    mut toggles: MessageReader<SimulatorSoftwareKeyboardRequest>,
    active: Query<Entity, With<ActiveSimulatorView>>,
    mut devices: Query<(Entity, &SimulatorDevice, &mut HardwareKeyboardState)>,
    wake: Option<Res<JobWake>>,
) {
    let poll = TaskPoll(wake.as_deref());
    for (_, _, mut state) in &mut devices {
        let completed = state
            .pending
            .as_mut()
            .and_then(|pending| poll.poll(&mut pending.task));
        if let Some(result) = completed {
            let pending = state.pending.take().unwrap();
            match result {
                Ok(()) => state.enabled = pending.enabled,
                Err(error) => tracing::error!("could not change simulator keyboard mode: {error}"),
            }
        }
    }

    let active = active.iter().next();
    for request in toggles.read() {
        let target = request
            .view
            .filter(|entity| devices.contains(*entity))
            .or_else(|| {
                super::ViewSelector(active).select(devices.iter().map(|(entity, _, _)| entity))
            });
        let Some(target) = target else {
            continue;
        };
        let Ok((_, _, mut state)) = devices.get_mut(target) else {
            continue;
        };
        let enabled = state
            .requested
            .back()
            .copied()
            .or_else(|| state.pending.as_ref().map(|pending| pending.enabled))
            .unwrap_or(state.enabled);
        state.requested.push_back(!enabled);
    }

    for (_, device, mut state) in &mut devices {
        if state.pending.is_some() {
            continue;
        }
        let Some(enabled) = state.requested.pop_front() else {
            continue;
        };
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let udid = device.udid.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = CoreSimulatorKeyboardHelper { udid, enabled }.request();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        state.pending = Some(HardwareKeyboardTask { enabled, task });
    }
}

impl HardwareKeyboardState {
    fn disabling() -> Self {
        Self {
            enabled: true,
            requested: VecDeque::from([false]),
            pending: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reattaching_simulator_device_resets_hardware_keyboard_state() {
        let mut app = App::new();
        app.add_observer(clear_hardware_keyboard)
            .add_systems(Update, initialize_hardware_keyboard);
        let view = app
            .world_mut()
            .spawn(SimulatorDevice {
                udid: "device-a".into(),
                name: "iPhone A".into(),
                version: None,
            })
            .id();
        app.update();
        {
            let mut state = app
                .world_mut()
                .get_mut::<HardwareKeyboardState>(view)
                .unwrap();
            state.enabled = false;
            state.requested.clear();
        }

        app.world_mut().entity_mut(view).remove::<SimulatorDevice>();
        assert!(app.world().get::<HardwareKeyboardState>(view).is_none());

        app.world_mut().entity_mut(view).insert(SimulatorDevice {
            udid: "device-b".into(),
            name: "iPhone B".into(),
            version: None,
        });
        app.update();

        let state = app.world().get::<HardwareKeyboardState>(view).unwrap();
        assert!(state.enabled);
        assert_eq!(state.requested, VecDeque::from([false]));
    }
}
