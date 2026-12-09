use super::attachment::Attempt;
use super::{
    ActiveSimulatorView, SimulatorDevice, SimulatorInputSet, SimulatorSoftwareKeyboardRequest,
};
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSError, NSString, NSUUID};
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::future::Future;
use std::io::Write;
use std::pin::Pin;
use std::process::Command;
use std::sync::OnceLock;
use std::task::{Context, Poll, Waker};
use vmux_ecs::JobWake;

pub(super) struct CoreSimulatorPlugin;

impl Plugin for CoreSimulatorPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(clear_hardware_keyboard).add_systems(
            Update,
            (
                initialize_hardware_keyboard,
                ApplyDeferred,
                update_hardware_keyboard,
            )
                .chain()
                .in_set(SimulatorInputSet),
        );
    }
}

impl CoreSimulatorPlugin {
    pub(super) fn exit_helper_if_requested() {
        let Some(request) = Self::helper_request() else {
            return;
        };
        let result =
            request.and_then(|(udid, enabled)| Self::set_hardware_keyboard(&udid, enabled));
        match result {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                let _ = writeln!(std::io::stderr(), "{error}");
                std::process::exit(1);
            }
        }
    }

    fn request_hardware_keyboard(udid: &str, enabled: bool) -> Result<(), String> {
        let executable =
            std::env::current_exe().map_err(|error| format!("could not locate Vmux: {error}"))?;
        let output = Command::new(executable)
            .arg("--vmux-core-simulator-keyboard")
            .arg(udid)
            .arg(if enabled { "enabled" } else { "disabled" })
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

    fn helper_request() -> Option<Result<(String, bool), String>> {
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
        Some(Ok((udid, enabled)))
    }

    fn set_hardware_keyboard(udid: &str, enabled: bool) -> Result<(), String> {
        autoreleasepool(|_| {
            Self::load_framework()?;
            let device = Self::find_device(udid)?;
            let selector = sel!(setHardwareKeyboardEnabled:keyboardType:error:);
            if !device.class().responds_to(selector) {
                return Err("CoreSimulator hardware keyboard control is unavailable".to_string());
            }
            let result: Result<(), Retained<NSError>> = unsafe {
                msg_send![
                    &*device,
                    setHardwareKeyboardEnabled: enabled,
                    keyboardType: 0u8,
                    error: _
                ]
            };
            result.map_err(|error| error.localizedDescription().to_string())
        })
    }

    fn find_device(udid: &str) -> Result<Retained<AnyObject>, String> {
        let class = AnyClass::get(c"SimServiceContext")
            .ok_or_else(|| "CoreSimulator service context is unavailable".to_string())?;
        if class
            .class_method(sel!(sharedServiceContextForDeveloperDir:error:))
            .is_none()
        {
            return Err("CoreSimulator service context lookup is unavailable".to_string());
        }
        let developer_directory = NSString::from_str(&Self::developer_directory()?);
        let mut context_error: Option<Retained<NSError>> = None;
        let context: Option<Retained<AnyObject>> = unsafe {
            msg_send![
                class,
                sharedServiceContextForDeveloperDir: &*developer_directory,
                error: &mut context_error
            ]
        };
        let context = context.ok_or_else(|| {
            Self::core_simulator_error("could not connect to CoreSimulator", context_error)
        })?;
        if !context
            .class()
            .responds_to(sel!(defaultDeviceSetWithError:))
        {
            return Err("CoreSimulator device set lookup is unavailable".to_string());
        }
        let mut device_set_error: Option<Retained<NSError>> = None;
        let device_set: Option<Retained<AnyObject>> =
            unsafe { msg_send![&*context, defaultDeviceSetWithError: &mut device_set_error] };
        let device_set = device_set.ok_or_else(|| {
            Self::core_simulator_error("could not load CoreSimulator devices", device_set_error)
        })?;
        if !device_set.class().responds_to(sel!(devices)) {
            return Err("CoreSimulator device listing is unavailable".to_string());
        }
        let devices: Retained<NSArray<AnyObject>> = unsafe { msg_send![&*device_set, devices] };
        for device in devices.iter() {
            if !device.class().responds_to(sel!(UDID)) {
                continue;
            }
            let identifier: Option<Retained<NSUUID>> = unsafe { msg_send![&*device, UDID] };
            if identifier.is_some_and(|identifier| identifier.UUIDString().to_string() == udid) {
                return Ok(device.clone());
            }
        }
        Err(format!("iOS Simulator {udid} is unavailable"))
    }

    fn developer_directory() -> Result<String, String> {
        if let Ok(path) = std::env::var("DEVELOPER_DIR")
            && !path.trim().is_empty()
        {
            return Ok(path);
        }
        let output = Command::new("xcode-select")
            .arg("--print-path")
            .output()
            .map_err(|error| format!("could not locate Xcode: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "could not locate Xcode: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let path = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if path.is_empty() {
            return Err("xcode-select returned an empty developer directory".to_string());
        }
        Ok(path)
    }

    fn load_framework() -> Result<(), String> {
        static LOADED: OnceLock<Result<(), String>> = OnceLock::new();
        LOADED
            .get_or_init(|| {
                let path = CString::new(
                    "/Library/Developer/PrivateFrameworks/CoreSimulator.framework/CoreSimulator",
                )
                .expect("CoreSimulator path has no null bytes");
                let handle =
                    unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
                if !handle.is_null() {
                    return Ok(());
                }
                let error = unsafe { libc::dlerror() };
                if error.is_null() {
                    return Err("could not load CoreSimulator".to_string());
                }
                Err(unsafe { CStr::from_ptr(error) }
                    .to_string_lossy()
                    .into_owned())
            })
            .clone()
    }

    fn core_simulator_error(prefix: &str, error: Option<Retained<NSError>>) -> String {
        match error {
            Some(error) => format!("{prefix}: {}", error.localizedDescription()),
            None => prefix.to_string(),
        }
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
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (_, _, mut state) in &mut devices {
        let completed = state.pending.as_mut().and_then(|pending| {
            match Future::poll(Pin::new(&mut pending.task), &mut context) {
                Poll::Ready(result) => Some(result),
                Poll::Pending => None,
            }
        });
        if let Some(result) = completed {
            let pending = state.pending.take().unwrap();
            match result {
                Ok(()) => state.enabled = pending.enabled,
                Err(error) => error!("could not change simulator keyboard mode: {error}"),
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
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let udid = device.udid.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = CoreSimulatorPlugin::request_hardware_keyboard(&udid, enabled);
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
