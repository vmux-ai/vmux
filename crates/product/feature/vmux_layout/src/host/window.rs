use crate::{
    LayoutStartupSet, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPosition},
    tab::Tab,
};
use bevy::asset::{Asset, Assets};
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, Window};
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::prelude::*;
use moonshine_save::prelude::*;
pub use shell::NewWindowWorkspace;
use shell::WindowShellPlugin;
#[cfg(test)]
pub(super) use spawn::TabSpawner;
pub(crate) use spawn::{LayoutSpawnPlugin, TabLayoutSpawnSet};
use vmux_command::{CommandInvocation, CommandRuntimePlugin};
use vmux_ecs::Active;
use vmux_ecs::store::StoreAppExt;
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
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_plugins((LayoutSpawnPlugin, WindowShellPlugin))
            .add_message::<MinimizeWindowRequest>()
            .add_message::<NewWindowRequest>()
            .add_message::<CloseFocusedWindowRequest>()
            .add_message::<ToggleFullscreenRequest>()
            .configure_sets(
                Update,
                vmux_command::ReadCommandRequests.after(WindowFocusSet),
            )
            .register_stored::<WindowGeometry>()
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
            .add_systems(Update, minimize_focused.in_set(LayoutRequestSet::Handle));

        app.init_resource::<Assets<WindowMaterial>>()
            .init_resource::<WindowBackground>();
    }
}

#[derive(SystemParam)]
pub struct FocusedWindow<'w, 's> {
    windows:
        Query<'w, 's, (Entity, Ref<'static, Active>), (With<Window>, Without<vmux_ecs::TuiWindow>)>,
}

impl FocusedWindow<'_, '_> {
    pub fn entity(&self) -> Option<Entity> {
        self.windows.iter().next().map(|(entity, _)| entity)
    }

    pub fn is_changed(&self) -> bool {
        self.windows.iter().any(|(_, active)| active.is_changed())
    }
}

#[vmux_command::command(message)]
#[derive(Message)]
struct MinimizeWindowRequest;

impl TryFrom<&CommandInvocation> for MinimizeWindowRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "minimize_window")
            .then_some(Self)
            .ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewWindowRequest;

impl TryFrom<&CommandInvocation> for NewWindowRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "new_window").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseFocusedWindowRequest;

impl TryFrom<&CommandInvocation> for CloseFocusedWindowRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "close_window").then_some(Self).ok_or(())
    }
}

#[vmux_command::command(message)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleFullscreenRequest;

impl TryFrom<&CommandInvocation> for ToggleFullscreenRequest {
    type Error = ();

    fn try_from(invocation: &CommandInvocation) -> Result<Self, Self::Error> {
        (invocation.id == "toggle_fullscreen")
            .then_some(Self)
            .ok_or(())
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowFocusSet;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowShellSet;

#[derive(Asset, TypePath)]
pub struct WindowMaterial;

pub const WINDOW_BACKGROUND_DARK_SRGB: [f32; 3] = [0.16, 0.16, 0.16];
pub const WINDOW_BACKGROUND_LIGHT_SRGB: [f32; 3] = [0.9, 0.9, 0.9];

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
pub struct WindowBackground(pub Color);

impl Default for WindowBackground {
    fn default() -> Self {
        if cfg!(target_os = "macos") {
            Self(Color::NONE)
        } else {
            Self(Color::BLACK)
        }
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

#[derive(Component)]
pub struct VmuxWindow;

impl VmuxWindow {
    pub const PIXELS_PER_METER: f32 = 100.0;
    pub const SIDE_SHEET_TOP_PADDING_PX: f32 = 22.0;
    pub const WEBVIEW_Z_BASE: f32 = 0.01;
    pub const WEBVIEW_Z_MAIN: f32 = 0.018;
    pub const WEBVIEW_Z_HEADER: f32 = 0.022;
    pub const WEBVIEW_Z_SIDE_SHEET: f32 = 0.022;
    pub const WEBVIEW_Z_MODAL: f32 = 0.06;
}

#[derive(Clone, Copy)]
pub struct WindowMeters<'a>(pub &'a Window);

impl WindowMeters<'_> {
    pub fn get(self) -> Vec2 {
        Vec2::new(self.0.width(), self.0.height()) / VmuxWindow::PIXELS_PER_METER
    }
}

#[derive(Component)]
pub struct Main;

#[derive(Component)]
pub struct MainColumn;

#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::layout::window"]
#[require(Save)]
pub struct WindowGeometry {
    pub fullscreen: bool,
    pub position: Option<IVec2>,
    pub size: Option<Vec2>,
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

#[derive(SystemParam)]
pub struct WindowHierarchy<'w, 's> {
    child_of: Query<'w, 's, &'static ChildOf>,
    host_windows: Query<'w, 's, &'static HostWindow>,
}

impl WindowHierarchy<'_, '_> {
    pub fn get(&self, entity: Entity) -> Option<Entity> {
        let mut current = entity;
        loop {
            if let Ok(host) = self.host_windows.get(current) {
                return Some(host.0);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.host_windows.is_empty()
    }
}

#[derive(SystemParam)]
pub struct WindowScope<'w, 's> {
    hierarchy: WindowHierarchy<'w, 's>,
    spaces: Query<
        'w,
        's,
        (Entity, Has<crate::space::CurrentSpace>, Has<Active>),
        With<crate::space::Space>,
    >,
    space_hierarchy: crate::space::SpaceHierarchy<'w, 's>,
}

impl WindowScope<'_, '_> {
    fn has_scoped_space(&self) -> bool {
        self.spaces
            .iter()
            .any(|(space, _, _)| self.hierarchy.get(space).is_some())
    }

    pub fn contains(&self, origin: Entity, candidate: Entity) -> bool {
        match (self.hierarchy.get(origin), self.hierarchy.get(candidate)) {
            (Some(origin), Some(candidate)) => origin == candidate,
            (None, None) => self.hierarchy.is_empty() && !self.has_scoped_space(),
            _ => false,
        }
    }

    pub fn current_space(&self, origin: Entity) -> Option<Entity> {
        if self.hierarchy.is_empty() && !self.has_scoped_space() {
            return self
                .spaces
                .iter()
                .find(|(_, current, _)| *current)
                .or_else(|| self.spaces.iter().find(|(_, _, active)| *active))
                .or_else(|| self.spaces.iter().next())
                .map(|(space, _, _)| space);
        }
        let window = self.hierarchy.get(origin)?;
        self.spaces
            .iter()
            .filter(|(space, _, _)| self.hierarchy.get(*space) == Some(window))
            .find(|(_, current, _)| *current)
            .or_else(|| {
                self.spaces
                    .iter()
                    .filter(|(space, _, _)| self.hierarchy.get(*space) == Some(window))
                    .find(|(_, _, active)| *active)
            })
            .map(|(space, _, _)| space)
    }

    pub fn contains_current_space(&self, origin: Entity, candidate: Entity) -> bool {
        if !self.has_scoped_space() && self.spaces.is_empty() {
            return self.contains(origin, candidate);
        }
        self.current_space(origin)
            .is_some_and(|space| self.space_hierarchy.get(candidate) == Some(space))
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
    settings: Res<LayoutSettings>,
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
        let m = WindowMeters(window).get();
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
