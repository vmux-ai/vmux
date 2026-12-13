use bevy::prelude::*;
use bevy::window::{
    CompositeAlphaMode, ExitCondition, Monitor, MonitorSelection, PrimaryMonitor, PrimaryWindow,
    WindowPlugin as BevyWindowPlugin, WindowPosition, WindowResolution,
};
use bevy_cef::prelude::HostWindow;
use vmux_ecs::WindowFullscreen;
#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use vmux_ecs::WindowFullscreenSet;
use vmux_ecs::store::WorkspaceRestore;
use vmux_layout::window::{
    CloseFocusedWindowRequest, FocusedWindow, NewWindowRequest, NewWindowWorkspace, VmuxWindow,
    WindowGeometry,
};

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
use bevy::window::WindowMode;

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
            ..default()
        }
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(crate) fn background_enabled_for(value: Option<&str>) -> bool {
        matches!(value, Some("1") | Some("true") | Some("yes"))
    }

    pub(crate) fn background_enabled() -> bool {
        #[cfg(target_os = "macos")]
        {
            crate::driver::macos_window::BackgroundWindow::enabled()
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::background_enabled_for(std::env::var("VMUX_BACKGROUND").ok().as_deref())
        }
    }

    pub(crate) fn config(secondary: bool) -> Window {
        let focused = !Self::background_enabled();
        Window {
            title: env!("VMUX_BUILD_TITLE").to_string(),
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
            visible: !cfg!(all(target_os = "macos", feature = "native-glass")),
            position: if secondary {
                WindowPosition::Automatic
            } else {
                WindowPosition::Centered(MonitorSelection::Primary)
            },
            resolution: WindowResolution::new(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT),
            ..default()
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
                    bevy::ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(vmux_command::ReadCommandRequests)
                    .before(vmux_layout::window::WindowShellSet),
            )
            .add_systems(
                Update,
                close_windows
                    .in_set(CloseWindowSet)
                    .after(vmux_command::ReadCommandRequests),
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
            .add_systems(Update, relocate_to_live_display);
        #[cfg(not(all(target_os = "macos", feature = "native-glass")))]
        app.add_message::<vmux_layout::window::ToggleFullscreenRequest>()
            .add_message::<vmux_input::ExitFullscreenShortcut>()
            .add_systems(
                Update,
                toggle_fullscreen.in_set(vmux_command::ReadCommandRequests),
            )
            .add_systems(
                Update,
                (fullscreen, restore_fullscreen).in_set(WindowFullscreenSet),
            );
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

struct MonitorBounds<'a>(&'a Monitor);

impl MonitorBounds<'_> {
    fn rect(&self) -> IRect {
        let min = self.0.physical_position;
        let size = IVec2::new(self.0.physical_width as i32, self.0.physical_height as i32);
        IRect::from_corners(min, min + size)
    }

    fn off_all_monitors(window: IRect, monitors: &[IRect]) -> bool {
        monitors
            .iter()
            .all(|monitor| monitor.intersect(window).is_empty())
    }

    fn logical(&self) -> (Vec2, Vec2) {
        let scale = if self.0.scale_factor.is_finite() && self.0.scale_factor > 0.0 {
            self.0.scale_factor as f32
        } else {
            1.0
        };
        let full = Vec2::new(
            (self.0.physical_width as f32 / scale).max(1.0),
            (self.0.physical_height as f32 / scale).max(1.0),
        );
        let usable_height =
            (full.y - MONITOR_INSET_HEIGHT_PX).max(full.y.min(MIN_FITTED_HEIGHT_PX));
        (full, Vec2::new(full.x, usable_height))
    }

    fn fit_size(&self, size: Vec2, clamp_default_usable: bool) -> Option<Vec2> {
        let (full, usable) = self.logical();
        let is_default = (size.x - DEFAULT_WINDOW_WIDTH as f32).abs() < 1.0
            && (size.y - DEFAULT_WINDOW_HEIGHT as f32).abs() < 1.0;
        let overflows_full = size.x > full.x || size.y > full.y;
        let overflows_default =
            clamp_default_usable && is_default && (size.x > usable.x || size.y > usable.y);
        if overflows_full || overflows_default {
            return Some(Vec2::new(size.x.min(usable.x), size.y.min(usable.y)));
        }
        None
    }

    fn select<'a>(
        monitors: &'a [(&'a Monitor, IRect, bool)],
        window_rect: Option<IRect>,
    ) -> Option<&'a Monitor> {
        if let Some(rect) = window_rect
            && let Some((monitor, _, _)) = monitors
                .iter()
                .find(|(_, bounds, _)| !bounds.intersect(rect).is_empty())
        {
            return Some(*monitor);
        }
        monitors
            .iter()
            .find(|(_, _, primary)| *primary)
            .or_else(|| monitors.first())
            .map(|(monitor, _, _)| *monitor)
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
    if monitors.is_empty() {
        return;
    }
    let live: Vec<(&Monitor, IRect, bool)> = monitors
        .iter()
        .map(|(monitor, primary)| (monitor, MonitorBounds(monitor).rect(), primary))
        .collect();
    let monitor_rects: Vec<IRect> = live.iter().map(|(_, rect, _)| *rect).collect();
    for (mut window, fullscreen) in &mut windows {
        let mut active_rect = None;
        if let WindowPosition::At(position) = window.position {
            let size = window.resolution.physical_size().as_ivec2();
            let window_rect = IRect::from_corners(position, position + size);
            if MonitorBounds::off_all_monitors(window_rect, &monitor_rects) {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                active_rect = Some(window_rect);
            }
        }
        if fullscreen.is_some_and(|state| state.0) {
            continue;
        }
        if let Some(monitor) = MonitorBounds::select(&live, active_rect)
            && let Some(fitted) = MonitorBounds(monitor).fit_size(window.resolution.size(), true)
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
    windows: Query<(Entity, Has<PrimaryWindow>), (With<Window>, Without<vmux_ecs::TuiWindow>)>,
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
    if let Ok((entity, mut window, pending, restore_done)) = window.single_mut() {
        let live: Vec<(&Monitor, IRect, bool)> = monitors
            .iter()
            .map(|(monitor, primary)| (monitor, MonitorBounds(monitor).rect(), primary))
            .collect();
        let monitor_rects: Vec<IRect> = live.iter().map(|(_, rect, _)| *rect).collect();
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
            if !monitor_rects.is_empty()
                && phys_rect
                    .is_some_and(|rect| MonitorBounds::off_all_monitors(rect, &monitor_rects))
            {
                window.position = WindowPosition::Centered(MonitorSelection::Primary);
            } else {
                window.position = WindowPosition::At(pos);
            }
        }
        if let Some(mut size) = geom.size {
            if let Some(monitor) = MonitorBounds::select(&live, phys_rect)
                && let Some(fitted) = MonitorBounds(monitor).fit_size(size, false)
            {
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

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn toggle_fullscreen(
    mut toggles: MessageReader<vmux_layout::window::ToggleFullscreenRequest>,
    mut exits: MessageReader<ExitFullscreenRequest>,
    mut shortcuts: MessageReader<vmux_input::ExitFullscreenShortcut>,
    mut windows: Query<&mut Window>,
) {
    let toggle_count = toggles.read().count();
    let exit = exits.read().count() > 0 || shortcuts.read().count() > 0;
    if toggle_count == 0 && !exit {
        return;
    }
    let mut target = None;
    for window in &mut windows {
        if window.focused {
            target = Some(window);
            break;
        }
        if target.is_none() {
            target = Some(window);
        }
    }
    let Some(mut window) = target else {
        return;
    };
    if exit {
        window.mode = WindowMode::Windowed;
    } else if toggle_count % 2 == 1 {
        let is_fullscreen = matches!(
            window.mode,
            WindowMode::BorderlessFullscreen(_) | WindowMode::Fullscreen(..)
        );
        window.mode = if is_fullscreen {
            WindowMode::Windowed
        } else {
            WindowMode::BorderlessFullscreen(MonitorSelection::Current)
        };
    }
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn fullscreen(mut windows: Query<(&Window, &mut WindowFullscreen)>) {
    for (window, mut fullscreen) in &mut windows {
        let is_fullscreen = matches!(
            window.mode,
            WindowMode::BorderlessFullscreen(_) | WindowMode::Fullscreen(..)
        );
        if fullscreen.0 != is_fullscreen {
            fullscreen.0 = is_fullscreen;
        }
    }
}

#[cfg(not(all(target_os = "macos", feature = "native-glass")))]
fn restore_fullscreen(
    mut window: Query<(Entity, &mut Window, &PendingFullscreenRestore), With<PrimaryWindow>>,
    mut commands: Commands,
) {
    let Ok((entity, mut window, pending)) = window.single_mut() else {
        return;
    };
    if pending.0 {
        window.mode = WindowMode::BorderlessFullscreen(MonitorSelection::Primary);
    }
    commands
        .entity(entity)
        .remove::<PendingFullscreenRestore>()
        .insert(WindowRestoreComplete);
}

#[cfg(test)]
mod tests;
