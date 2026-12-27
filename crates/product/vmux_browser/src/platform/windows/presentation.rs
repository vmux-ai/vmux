use std::ffi::c_void;
use std::ptr::from_mut;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_input::mouse::MouseWheel;
use bevy_window::prelude::*;
use vmux_contract::layout::window::FocusedWindow;

use super::super::win32_codec::{
    WIN32_WHEEL_DELTA, Win32ClientPoint, Win32DeviceScaleFactor, Win32DipPoint,
    Win32NormalizedWheel, Win32WheelInput, Win32WindowDpi, WindowsCefEnvironment,
    WindowsPresentationPolicy,
};

use super::{
    GetActiveWindow, GetDpiForWindow, IsWindow, ScreenToClient, SystemParametersInfoW,
    Win32EnvProbe, Win32Point,
};

const SPI_GETWHEELSCROLLLINES: u32 = 0x0068;

pub(super) struct PresentationPlatformPlugin;

impl Plugin for PresentationPlatformPlugin {
    fn build(&self, app: &mut App) {
        let env = WindowsCefEnvironment::from(Win32EnvProbe);
        let policy = WindowsPresentationPolicy::from(&env);
        let mut scroll_lines: u32 = 3;
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETWHEELSCROLLLINES,
                0,
                from_mut(&mut scroll_lines).cast::<c_void>(),
                0,
            );
        }
        app.add_systems(
            Update,
            (initialize_metrics, sync_metrics, sync_wheel_metrics).chain(),
        );
        app.world_mut().spawn((
            Name::new("Windows presentation"),
            WindowsPresentationState {
                policy,
                scroll_lines,
                last_wheel: Win32NormalizedWheel::default(),
            },
        ));
    }
}

#[derive(Component, Clone, Copy, Debug)]
struct WindowsPresentationState {
    policy: WindowsPresentationPolicy,
    scroll_lines: u32,
    last_wheel: Win32NormalizedWheel,
}

#[derive(Component, Default, Clone, Copy, Debug)]
struct Win32WindowMetrics {
    dpi: u32,
    scale_factor: f32,
    client_origin: Win32DipPoint,
}

fn initialize_metrics(
    windows: Populated<Entity, (With<Window>, Without<Win32WindowMetrics>)>,
    mut commands: Commands,
) {
    for window in &windows {
        commands
            .entity(window)
            .insert(Win32WindowMetrics::default());
    }
}

fn sync_metrics(
    _non_send: NonSendMarker,
    focused_window: FocusedWindow,
    mut windows: Populated<(Entity, &mut Win32WindowMetrics), With<Window>>,
) {
    let host_hwnd = unsafe { GetActiveWindow() };
    if host_hwnd.is_null() || unsafe { IsWindow(host_hwnd) == 0 } {
        return;
    }
    let dpi = unsafe { GetDpiForWindow(host_hwnd) };
    let scale = Win32DeviceScaleFactor::from(Win32WindowDpi(dpi));
    let mut origin = Win32Point::default();
    let translated = unsafe { ScreenToClient(host_hwnd, &mut origin) != 0 };
    let client_origin = if translated {
        Win32DipPoint::from((
            Win32ClientPoint {
                x: origin.x,
                y: origin.y,
            },
            scale,
        ))
    } else {
        Win32DipPoint::default()
    };
    for (window, mut metrics) in &mut windows {
        if Some(window) != focused_window.entity() {
            continue;
        }
        if metrics.dpi != dpi
            || (metrics.scale_factor - scale.0).abs() > f32::EPSILON
            || metrics.client_origin != client_origin
        {
            metrics.dpi = dpi;
            metrics.scale_factor = scale.0;
            metrics.client_origin = client_origin;
        }
    }
}

fn sync_wheel_metrics(
    mut wheels: PopulatedMessageReader<MouseWheel>,
    mut state: Single<&mut WindowsPresentationState>,
) {
    let _surface = state.policy.surface;
    for wheel in wheels.read() {
        let raw_delta_x = (wheel.x * (WIN32_WHEEL_DELTA as f32))
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
        let raw_delta_y = (wheel.y * (WIN32_WHEEL_DELTA as f32))
            .clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
        let next = Win32NormalizedWheel::from(Win32WheelInput {
            raw_delta_x,
            raw_delta_y,
            lines_per_notch: state.scroll_lines,
        });
        if state.last_wheel != next {
            state.last_wheel = next;
        }
    }
}
