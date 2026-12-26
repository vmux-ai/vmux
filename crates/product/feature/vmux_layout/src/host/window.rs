use crate::{
    LayoutStartupSet, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    platform::{Host, LayoutPlatform},
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPosition},
    tab::Tab,
};
use bevy::asset::{Asset, Assets};
use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, Window};
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::prelude::*;
pub use shell::NewWindowWorkspace;
use shell::WindowShellPlugin;
pub(crate) use spawn::{LayoutSpawnPlugin, TabLayoutSpawnSet};
use vmux_ecs::Active;
pub use vmux_ecs::layout::window::{
    FocusedWindow, Main, MainColumn, VmuxWindow, WindowGeometry, WindowHierarchy, WindowHost,
    WindowScope,
};
use vmux_ecs::store::WorkspaceStoredPlugin;
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_flex::prelude::*;

use super::command::LayoutRequestSet;

mod shell;
mod spawn;
#[cfg(test)]
mod tests;

pub struct WindowLayoutPlugin;

impl Plugin for WindowLayoutPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
        app.add_plugins((
            LayoutSpawnPlugin,
            WindowShellPlugin,
            vmux_feature::command::CommandMessagePlugin {
                registrations: &[
                    MinimizeWindowRequest::COMMAND_MESSAGE,
                    NewWindowRequest::COMMAND_MESSAGE,
                    CloseFocusedWindowRequest::COMMAND_MESSAGE,
                    ToggleFullscreenRequest::COMMAND_MESSAGE,
                ],
            },
        ))
        .add_message::<MinimizeWindowRequest>()
        .add_message::<NewWindowRequest>()
        .add_message::<CloseFocusedWindowRequest>()
        .add_message::<ToggleFullscreenRequest>()
        .configure_sets(
            Update,
            vmux_ecs::CommandSet::ReadRequests.after(WindowFocusSet),
        )
        .add_plugins(WorkspaceStoredPlugin::<WindowGeometry>::default())
        .register_type::<Option<IVec2>>()
        .register_type::<Option<Vec2>>()
        .add_systems(
            Startup,
            (focused, ApplyDeferred)
                .chain()
                .in_set(LayoutStartupSet::Window),
        )
        .add_systems(
            Startup,
            request_default.in_set(LayoutStartupSet::DefaultTab),
        )
        .add_systems(
            Startup,
            fit_to_screen
                .in_set(LayoutStartupSet::Post)
                .after(crate::stack::OpenStartupPageSet),
        )
        .add_systems(
            PostUpdate,
            (fit_to_screen, persist, gap.before(LayoutSystems::Layout)),
        )
        .add_systems(
            Update,
            (focused, ApplyDeferred).chain().in_set(WindowFocusSet),
        )
        .add_observer(sync_host_on_insert)
        .add_observer(clear_host_on_remove)
        .add_systems(First, sync_host_changes)
        .add_systems(Update, minimize_focused.in_set(LayoutRequestSet::Handle));

        app.init_resource::<Assets<WindowMaterial>>();
        let world = app.world_mut();
        if world
            .query::<&WindowBackground>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Window background"), WindowBackground::default()));
        }
    }
}

fn sync_host_on_insert(
    trigger: On<Insert<HostWindow>>,
    hosts: Query<(&HostWindow, Option<&WindowHost>)>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    let Ok((host, existing)) = hosts.get(entity) else {
        return;
    };
    if existing.is_some_and(|existing| existing.0 == host.0) {
        return;
    }
    commands.entity(entity).try_insert(WindowHost(host.0));
}

fn clear_host_on_remove(trigger: On<Remove<HostWindow>>, mut commands: Commands) {
    commands.entity(trigger.entity).try_remove::<WindowHost>();
}

fn sync_host_changes(
    changed: Query<(Entity, &HostWindow, Option<&mut WindowHost>), Changed<HostWindow>>,
    mut commands: Commands,
) {
    for (entity, host, existing) in changed {
        match existing {
            Some(mut existing) => {
                if existing.0 != host.0 {
                    existing.0 = host.0;
                }
            }
            None => {
                commands.entity(entity).try_insert(WindowHost(host.0));
            }
        }
    }
}

#[vmux_feature::command::command("minimize_window")]
#[derive(Message)]
struct MinimizeWindowRequest;

#[vmux_feature::command::command("new_window")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewWindowRequest;

#[vmux_feature::command::command("close_window")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseFocusedWindowRequest;

#[vmux_feature::command::command("toggle_fullscreen")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleFullscreenRequest;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowFocusSet;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowShellSet;

#[derive(Asset, TypePath)]
pub struct WindowMaterial;

pub const WINDOW_BACKGROUND_DARK_SRGB: [f32; 3] = [0.16, 0.16, 0.16];
pub const WINDOW_BACKGROUND_LIGHT_SRGB: [f32; 3] = [0.9, 0.9, 0.9];

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct WindowBackground(pub Color);

impl Default for WindowBackground {
    fn default() -> Self {
        Self(Host::default_window_background())
    }
}

fn minimize_focused(
    mut reader: MessageReader<MinimizeWindowRequest>,
    focused_window: FocusedWindow,
) {
    for _ in reader.read() {
        let Some(entity) = focused_window.entity() else {
            continue;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            if let Some(winit_win) = winit_windows.get_window(entity) {
                winit_win.set_minimized(true);
            }
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowMeters(pub Vec2);

impl From<&Window> for WindowMeters {
    fn from(window: &Window) -> Self {
        Self(Vec2::new(window.width(), window.height()) / VmuxWindow::PIXELS_PER_METER)
    }
}

fn focused(
    windows: Query<
        (Entity, &Window, Has<PrimaryWindow>, Has<Active>),
        Without<vmux_ecs::TuiWindow>,
    >,
    mut commands: Commands,
) {
    let next = windows
        .iter()
        .find_map(|(entity, window, _, _)| (window.visible && window.focused).then_some(entity))
        .or_else(|| {
            windows.iter().find_map(|(entity, window, _, active)| {
                (active && window.visible).then_some(entity)
            })
        })
        .or_else(|| {
            windows.iter().find_map(|(entity, window, primary, _)| {
                (primary && window.visible).then_some(entity)
            })
        })
        .or_else(|| {
            windows
                .iter()
                .find_map(|(entity, window, _, _)| window.visible.then_some(entity))
        })
        .or_else(|| windows.iter().next().map(|(entity, _, _, _)| entity));
    for (entity, _, _, active) in &windows {
        if next == Some(entity) && !active {
            commands.entity(entity).insert(Active);
        } else if next != Some(entity) && active {
            commands.entity(entity).remove::<Active>();
        }
    }
}

fn request_default(
    tab_q: Query<(), With<Tab>>,
    hierarchy: WindowHierarchy,
    primary_window: Query<Entity, With<PrimaryWindow>>,
    focused_space: crate::space::FocusedSpace,
    mut requests: MessageWriter<TabLayoutSpawnRequest>,
) {
    if !tab_q.is_empty() {
        return;
    }

    let Some((space, startup_dir)) = focused_space.get() else {
        return;
    };
    requests.write(TabLayoutSpawnRequest {
        space,
        primary_window: hierarchy
            .get(space)
            .or_else(|| primary_window.single().ok())
            .unwrap_or(Entity::PLACEHOLDER),
        name: None,
        startup_dir: startup_dir.clone(),
        content: TabLayoutSpawnContent::startup_url_or_prompt(),
        clear_pending_stack: false,
        focus: true,
        retire_tab: None,
    });
}

fn persist(
    settings: Query<Ref<LayoutSettings>>,
    transitions: Query<(), With<crate::toggle::LayoutTransition>>,
    hidden_windows: Query<(), With<crate::toggle::LayoutHidden>>,
    mut window_q: Query<
        (&HostWindow, &mut Node),
        (With<VmuxWindow>, Without<SideSheet>, Without<MainColumn>),
    >,
    mut main_column_q: Query<
        &mut Node,
        (With<MainColumn>, Without<VmuxWindow>, Without<SideSheet>),
    >,
    mut sheet_q: Query<
        (&SideSheetPosition, &mut Node),
        (With<SideSheet>, Without<VmuxWindow>, Without<MainColumn>),
    >,
) {
    let Ok(settings) = settings.single() else {
        return;
    };
    if !settings.is_changed() {
        return;
    }

    let pad_top = settings.window.pad_top();
    let pad_right = settings.window.pad_right();
    let pad_bottom = settings.window.pad_bottom();
    let pad_left = settings.window.pad_left();
    let gap = crate::event::SIDE_SHEET_GAP_PX;
    let configured_width =
        crate::event::SideSheetResizeEvent::live(settings.side_sheet.width).clamped();
    for (host, mut node) in &mut window_q {
        if transitions.contains(host.0) {
            continue;
        }
        let full_padding = hidden_windows.contains(host.0);
        node.padding = UiRect {
            top: Val::Px(if full_padding { pad_top } else { 0.0 }),
            left: Val::Px(if full_padding { pad_left } else { 0.0 }),
            right: Val::Px(pad_right),
            bottom: Val::Px(pad_bottom),
        };
        node.column_gap = Val::Px(if full_padding { 0.0 } else { gap });
    }

    for _ in &mut main_column_q {}

    for (pos, mut node) in &mut sheet_q {
        match pos {
            SideSheetPosition::Left => {
                if !matches!(node.width, Val::Px(width) if width > 0.0) {
                    node.width = Val::Px(configured_width);
                }
            }
            SideSheetPosition::Right => {
                node.right = Val::Px(pad_right);
                node.top = Val::Px(pad_top);
                node.bottom = Val::Px(pad_bottom);
            }
            SideSheetPosition::Bottom => {
                node.left = Val::Px(pad_left);
                node.right = Val::Px(pad_right);
                node.bottom = Val::Px(pad_bottom);
            }
        }
    }
}

fn gap(
    layout_focus: crate::stack::LayoutFocus,
    active_tabs: Query<
        Entity,
        (
            With<Tab>,
            With<Active>,
            Without<crate::presentation::Retiring>,
        ),
    >,
    hierarchy: WindowHierarchy,
    roots: Query<&HostWindow, With<VmuxWindow>>,
    mut main_column_q: Query<(&ChildOf, &mut Node), With<MainColumn>>,
) {
    for (parent, mut node) in &mut main_column_q {
        let pane_count = roots
            .get(parent.parent())
            .ok()
            .and_then(|host| {
                active_tabs
                    .iter()
                    .find(|tab| hierarchy.get(*tab) == Some(host.0))
            })
            .map(|tab| layout_focus.leaves(tab).len())
            .unwrap_or(0);
        let target = if pane_count > 1 {
            crate::event::PANE_GAP_PX
        } else {
            0.0
        };
        let current = match node.row_gap {
            Val::Px(v) => v,
            _ => f32::NAN,
        };
        if (current - target).abs() > 0.01 {
            node.row_gap = Val::Px(target);
        }
    }
}

fn fit_to_screen(
    windows: Query<&Window>,
    mut roots: Query<(&HostWindow, &mut Transform), With<VmuxWindow>>,
) {
    for (host, mut transform) in &mut roots {
        let Ok(window) = windows.get(host.0) else {
            continue;
        };
        let m = WindowMeters::from(window).0;
        let translation = Vec3::new(0.0, m.y * 0.5, 0.0);
        let scale = Vec3::new(m.x, m.y, 1.0);
        if transform.translation.abs_diff_eq(translation, 0.0005)
            && transform.scale.abs_diff_eq(scale, 0.001)
        {
            continue;
        }
        transform.translation = translation;
        transform.scale = scale;
    }
}
