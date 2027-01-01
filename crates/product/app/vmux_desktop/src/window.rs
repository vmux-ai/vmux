use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_window::prelude::*;
use bevy_window::{
    CompositeAlphaMode, ExitCondition, Monitor, MonitorSelection, PrimaryMonitor, PrimaryWindow,
    WindowPlugin as BevyWindowPlugin, WindowPosition, WindowResolution,
};
use vmux_cef::prelude::HostWindow;
use vmux_contract::store::WorkspaceRestore;
use vmux_ecs::WindowFullscreen;
use vmux_shell::space::FocusedSpace;
use vmux_shell::window::{
    CloseFocusedWindowRequest, FocusedWindow, NewWindowRequest, NewWindowWorkspace, VmuxWindow,
    WindowGeometry, WindowShellSet,
};

use crate::platform::{
    DesktopEnvConfig, STARTS_HIDDEN_FOR_NATIVE_GLASS, WindowAppId, WindowFullscreenPlatformPlugin,
};

pub(crate) const DEFAULT_WINDOW_WIDTH: u32 = 1400;
pub(crate) const DEFAULT_WINDOW_HEIGHT: u32 = 860;
const MONITOR_INSET_HEIGHT_PX: f32 = 80.0;
const MIN_FITTED_HEIGHT_PX: f32 = 480.0;

#[derive(Clone, Copy)]
pub(crate) struct DesktopWindow(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct BackgroundLaunch(pub(crate) bool);

impl From<Option<&str>> for BackgroundLaunch {
    fn from(value: Option<&str>) -> Self {
        Self(matches!(value, Some("1") | Some("true") | Some("yes")))
    }
}

impl From<DesktopWindow> for BevyWindowPlugin {
    fn from(spec: DesktopWindow) -> Self {
        BevyWindowPlugin {
            primary_window: Some(Window::from(spec)),
            close_when_requested: false,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        }
    }
}

impl From<DesktopWindow> for Window {
    fn from(spec: DesktopWindow) -> Self {
        let focused = !DesktopEnvConfig::from(()).background;
        Window {
            title: env!("VMUX_BUILD_TITLE").to_string(),
            name: Option::from(WindowAppId),
            transparent: true,
            composite_alpha_mode: CompositeAlphaMode::PostMultiplied,
            decorations: true,
            titlebar_shown: true,
            titlebar_transparent: true,
            titlebar_show_title: false,
            titlebar_show_buttons: false,
            movable_by_window_background: false,
            fullsize_content_view: true,
            resizable: true,
            ime_enabled: true,
            focused,
            visible: !STARTS_HIDDEN_FOR_NATIVE_GLASS,
            position: if spec.0 {
                WindowPosition::Automatic
            } else {
                WindowPosition::Centered(MonitorSelection::Primary)
            },
            resolution: WindowResolution::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            ..Default::default()
        }
    }
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CloseWindowSet;

pub struct WindowPlugin;

impl Plugin for WindowPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CloseVmuxWindow>()
            .add_message::<ExitFullscreenRequest>()
            .add_systems(PreUpdate, ensure_state)
            .add_systems(
                Update,
                (open_windows, close_focused_windows, ApplyDeferred)
                    .chain()
                    .in_set(vmux_command::ReadCommandRequests)
                    .before(WindowShellSet),
            )
            .add_systems(
                Update,
                close_windows
                    .in_set(CloseWindowSet)
                    .after(vmux_ecs::CommandSet::ReadRequests),
            )
            .add_systems(
                Update,
                (
                    ensure_geometry_singleton,
                    restore_geometry,
                    capture_geometry,
                )
                    .chain(),
            )
            .add_systems(Update, relocate_to_live_display)
            .add_plugins(WindowFullscreenPlatformPlugin);
    }
}

#[derive(Message, Clone, Copy)]
pub(crate) struct CloseVmuxWindow(pub Entity);

#[derive(Message, Clone, Copy)]
pub(crate) struct ExitFullscreenRequest;

#[derive(Component, Debug)]
pub(crate) struct PendingFullscreenRestore(pub bool);

#[derive(Component, Default, Debug)]
pub(crate) struct WindowRestoreComplete;

#[derive(Clone, Copy)]
struct MonitorBounds {
    rect: IRect,
    width: u32,
    height: u32,
    scale_factor: f64,
    primary: bool,
}

impl From<(&Monitor, bool)> for MonitorBounds {
    fn from((monitor, primary): (&Monitor, bool)) -> Self {
        let min = monitor.physical_position;
        let size = IVec2::new(
            monitor.physical_width as i32,
            monitor.physical_height as i32,
        );
        Self {
            rect: IRect::from_corners(min, min + size),
            width: monitor.physical_width,
            height: monitor.physical_height,
            scale_factor: monitor.scale_factor,
            primary,
        }
    }
}

#[derive(Clone, Copy)]
struct MonitorOutside<'a>(&'a [MonitorBounds], IRect);

impl From<MonitorOutside<'_>> for bool {
    fn from(MonitorOutside(monitors, window): MonitorOutside<'_>) -> Self {
        monitors
            .iter()
            .all(|monitor| monitor.rect.intersect(window).is_empty())
    }
}

#[derive(Clone, Copy)]
struct MonitorFit<'a> {
    monitors: &'a [MonitorBounds],
    window_rect: Option<IRect>,
    size: Vec2,
    clamp_default_usable: bool,
}

impl From<MonitorFit<'_>> for Option<Vec2> {
    fn from(input: MonitorFit<'_>) -> Self {
        let mut selected = None;
        let mut fallback = None;
        for monitor in input.monitors {
            if let Some(rect) = input.window_rect
                && !monitor.rect.intersect(rect).is_empty()
            {
                selected = Some(monitor);
                break;
            }
            if monitor.primary || fallback.is_none() {
                fallback = Some(monitor);
            }
        }
        let monitor = selected.or(fallback)?;
        let scale = if monitor.scale_factor.is_finite() && monitor.scale_factor > 0.0 {
            monitor.scale_factor as f32
        } else {
            1.0
        };
        let full = Vec2::new(
            (monitor.width as f32 / scale).max(1.0),
            (monitor.height as f32 / scale).max(1.0),
        );
        let usable_height =
            (full.y - MONITOR_INSET_HEIGHT_PX).max(full.y.min(MIN_FITTED_HEIGHT_PX));
        let usable = Vec2::new(full.x, usable_height);
        let is_default = (input.size.x - DEFAULT_WINDOW_WIDTH as f32).abs() < 1.0
            && (input.size.y - DEFAULT_WINDOW_HEIGHT as f32).abs() < 1.0;
        let overflows_full = input.size.x > full.x || input.size.y > full.y;
        let overflows_default = input.clamp_default_usable
            && is_default
            && (input.size.x > usable.x || input.size.y > usable.y);
        (overflows_full || overflows_default)
            .then(|| Vec2::new(input.size.x.min(usable.x), input.size.y.min(usable.y)))
    }
}

fn relocate_to_live_display(
    monitors_added: Query<(), Added<Monitor>>,
    monitors_removed: RemovedComponents<Monitor>,
    monitors: Query<(&Monitor, Has<PrimaryMonitor>)>,
    mut windows: Query<(&mut Window, Option<&WindowFullscreen>)>,
) {
    if monitors_added.is_empty() && monitors_removed.is_empty() {
        return;
    }
    let displays: Vec<MonitorBounds> = monitors.iter().map(MonitorBounds::from).collect();
    if displays.is_empty() {
        return;
    }
    for (mut window, fullscreen) in &mut windows {
        let mut active_rect = None;
        if let WindowPosition::At(position) = window.position {
            let size = window.resolution.physical_size().as_ivec2();
            let window_rect = IRect::from_corners(position, position + size);
            if bool::from(MonitorOutside(&displays, window_rect)) {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                active_rect = Some(window_rect);
            }
        }
        if fullscreen.is_some_and(|state| state.0) {
            continue;
        }
        if let Some(fitted) = Option::<Vec2>::from(MonitorFit {
            monitors: &displays,
            window_rect: active_rect,
            size: window.resolution.size(),
            clamp_default_usable: true,
        }) {
            window.resolution.set(fitted.x, fitted.y);
        }
    }
}

fn open_windows(
    mut reader: MessageReader<NewWindowRequest>,
    focused: FocusedWindow,
    focused_space: FocusedSpace,
    mut commands: Commands,
) {
    for _ in reader.read() {
        let source_space = focused_space.entity();
        if let Some(window) = focused.entity() {
            commands.entity(window).remove::<vmux_ecs::Active>();
        }
        commands.spawn((
            Window::from(DesktopWindow(true)),
            NewWindowWorkspace::from(source_space),
            vmux_ecs::Active,
        ));
    }
}

fn close_focused_windows(
    mut reader: MessageReader<CloseFocusedWindowRequest>,
    focused: FocusedWindow,
    mut close: MessageWriter<CloseVmuxWindow>,
) {
    for _ in reader.read() {
        if let Some(window) = focused.entity() {
            close.write(CloseVmuxWindow(window));
        }
    }
}

fn close_windows(
    mut requests: MessageReader<CloseVmuxWindow>,
    windows: Query<(Entity, Has<PrimaryWindow>), (With<Window>, Without<vmux_contract::TuiWindow>)>,
    roots: Query<(Entity, &HostWindow), With<VmuxWindow>>,
    mut hide_windows: MessageWriter<crate::runtime::HideAllWindowsRequest>,
    mut commands: Commands,
) {
    let mut remaining: Vec<(Entity, bool)> = windows.iter().collect();
    for request in requests.read() {
        let Some(index) = remaining
            .iter()
            .position(|(window, _)| *window == request.0)
        else {
            continue;
        };
        if remaining.len() <= 1 {
            hide_windows.write(crate::runtime::HideAllWindowsRequest);
            continue;
        }
        remaining.remove(index);
        for (root, host) in &roots {
            if host.0 == request.0 {
                commands.entity(root).despawn();
            }
        }
        if windows.get(request.0).is_ok() {
            commands.entity(request.0).despawn();
        }
    }
    if remaining.iter().all(|(_, primary)| !*primary)
        && let Some((next, _)) = remaining.first()
    {
        commands
            .entity(*next)
            .insert((PrimaryWindow, WindowRestoreComplete));
    }
}

fn ensure_state(
    windows: Query<Entity, (With<Window>, Without<WindowFullscreen>)>,
    mut commands: Commands,
) {
    for entity in &windows {
        commands.entity(entity).insert(WindowFullscreen::default());
    }
}

fn ensure_geometry_singleton(
    restore: Single<&WorkspaceRestore>,
    existing: Query<(), With<WindowGeometry>>,
    mut commands: Commands,
) {
    if !restore.complete || !existing.is_empty() {
        return;
    }
    commands.spawn(WindowGeometry::default());
}

fn restore_geometry(
    geometry: Query<&WindowGeometry, Added<WindowGeometry>>,
    monitors: Query<(&Monitor, Has<PrimaryMonitor>)>,
    mut window: Query<
        (
            Entity,
            &mut Window,
            Has<PendingFullscreenRestore>,
            Has<WindowRestoreComplete>,
        ),
        With<PrimaryWindow>,
    >,
    mut commands: Commands,
) {
    let Some(geom) = geometry.iter().next().copied() else {
        return;
    };
    let displays: Vec<MonitorBounds> = monitors.iter().map(MonitorBounds::from).collect();
    if let Ok((entity, mut window, pending, restore_done)) = window.single_mut() {
        let scale = window.resolution.scale_factor().max(1.0);
        let size_logical = geom.size.unwrap_or_else(|| window.resolution.size());
        let phys_rect = geom.position.map(|pos| {
            let phys_size = IVec2::new(
                (size_logical.x * scale).round() as i32,
                (size_logical.y * scale).round() as i32,
            );
            IRect::from_corners(pos, pos + phys_size)
        });
        if let Some(pos) = geom.position {
            if !displays.is_empty()
                && phys_rect.is_some_and(|rect| bool::from(MonitorOutside(&displays, rect)))
            {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                window.position = WindowPosition::At(pos);
            }
        }
        if let Some(mut size) = geom.size {
            if let Some(fitted) = Option::<Vec2>::from(MonitorFit {
                monitors: &displays,
                window_rect: phys_rect,
                size,
                clamp_default_usable: false,
            }) {
                size = fitted;
            }
            window.resolution.set(size.x, size.y);
        }
        if !pending && !restore_done {
            commands
                .entity(entity)
                .insert(PendingFullscreenRestore(geom.fullscreen));
        }
    }
}

fn capture_geometry(
    window: Query<(&Window, &WindowFullscreen), (With<PrimaryWindow>, With<WindowRestoreComplete>)>,
    mut geometry: Query<&mut WindowGeometry>,
) {
    let Ok((window, fullscreen)) = window.single() else {
        return;
    };
    let Ok(mut geom) = geometry.single_mut() else {
        return;
    };

    let mut next = *geom;
    next.fullscreen = fullscreen.0;
    if !fullscreen.0 {
        if let WindowPosition::At(p) = window.position {
            next.position = Some(p);
        }
        let size = window.resolution.size();
        if size.x >= 100.0 && size.y >= 100.0 {
            next.size = Some(size);
        }
    }
    if next != *geom {
        *geom = next;
    }
}

#[cfg(test)]
mod tests;
