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
use vmux_layout::window::{
    CloseFocusedWindowRequest, FocusedWindow, NewWindowRequest, NewWindowWorkspace, VmuxWindow,
    WindowGeometry,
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

impl From<DesktopWindow> for Window {
    fn from(spec: DesktopWindow) -> Self {
        DesktopWindow::config(spec.0)
    }
}

impl DesktopWindow {
    pub(crate) fn primary_plugin() -> BevyWindowPlugin {
        BevyWindowPlugin {
            primary_window: Some(Self::config(false)),
            close_when_requested: false,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        }
    }

    pub(crate) fn background_enabled_for(value: Option<&str>) -> bool {
        matches!(value, Some("1") | Some("true") | Some("yes"))
    }

    pub(crate) fn background_enabled() -> bool {
        DesktopEnvConfig::from(()).background
    }

    pub(crate) fn config(secondary: bool) -> Window {
        let focused = !Self::background_enabled();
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
            position: if secondary {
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
                (
                    open_windows,
                    close_focused_windows,
                    bevy_ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(vmux_command::ReadCommandRequests)
                    .before(vmux_layout::window::WindowShellSet),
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

impl MonitorBounds {
    fn off_all(monitors: &[Self], window: IRect) -> bool {
        monitors
            .iter()
            .all(|monitor| monitor.rect.intersect(window).is_empty())
    }

    fn fit_for_rect(
        monitors: &[Self],
        window_rect: Option<IRect>,
        size: Vec2,
        clamp_default_usable: bool,
    ) -> Option<Vec2> {
        let mut selected = None;
        let mut fallback = None;
        for monitor in monitors {
            if let Some(rect) = window_rect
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
        let is_default = (size.x - DEFAULT_WINDOW_WIDTH as f32).abs() < 1.0
            && (size.y - DEFAULT_WINDOW_HEIGHT as f32).abs() < 1.0;
        let overflows_full = size.x > full.x || size.y > full.y;
        let overflows_default =
            clamp_default_usable && is_default && (size.x > usable.x || size.y > usable.y);
        (overflows_full || overflows_default)
            .then(|| Vec2::new(size.x.min(usable.x), size.y.min(usable.y)))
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
            if MonitorBounds::off_all(&displays, window_rect) {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                active_rect = Some(window_rect);
            }
        }
        if fullscreen.is_some_and(|state| state.0) {
            continue;
        }
        if let Some(fitted) =
            MonitorBounds::fit_for_rect(&displays, active_rect, window.resolution.size(), true)
        {
            window.resolution.set(fitted.x, fitted.y);
        }
    }
}

fn open_windows(
    mut reader: MessageReader<NewWindowRequest>,
    focused: FocusedWindow,
    focused_space: vmux_layout::space::FocusedSpace,
    mut commands: Commands,
) {
    for _ in reader.read() {
        let source_space = focused_space.entity();
        if let Some(window) = focused.entity() {
            commands.entity(window).remove::<vmux_ecs::Active>();
        }
        commands.spawn((
            DesktopWindow::config(true),
            NewWindowWorkspace::from_space(source_space),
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
                && phys_rect.is_some_and(|rect| MonitorBounds::off_all(&displays, rect))
            {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                window.position = WindowPosition::At(pos);
            }
        }
        if let Some(mut size) = geom.size {
            if let Some(fitted) = MonitorBounds::fit_for_rect(&displays, phys_rect, size, false) {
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
