use crate::{
    LauncherDismissRequest, LayoutStartupSet, TabLayoutSpawnContent, TabLayoutSpawnRequest,
    event::PANE_GAP_PX,
    pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection, PaneSplitGaps},
    platform::DEFAULT_WINDOW_BACKGROUND,
    presentation::Transition,
    settings::LayoutSettings,
    side_sheet::{SideSheet, SideSheetPosition},
    space::Space,
    stack::{OpenStartupPageSet, StackBundle},
    tab::{Tab, TabBundle},
};
use bevy_app::prelude::*;
use bevy_asset::{Asset, Assets};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use bevy_math::prelude::*;
use bevy_reflect::prelude::*;
use bevy_transform::prelude::*;
use bevy_window::{PrimaryWindow, Window};
use bevy_winit::WINIT_WINDOWS;
pub use shell::NewWindowWorkspace;
use shell::WindowShellPlugin;
pub(crate) use spawn::TabLayoutSpawnSet;
use vmux_cef::prelude::*;
pub use vmux_contract::layout::window::{
    FocusedWindow, Main, MainColumn, VmuxWindow, WindowGeometry, WindowHierarchy, WindowHost,
    WindowScope,
};
pub use vmux_contract::layout::{
    WINDOW_BACKGROUND_DARK_SRGB, WINDOW_BACKGROUND_LIGHT_SRGB, WindowBackground,
};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::{EffectiveStartupUrl, PendingPrompt};
use vmux_ecs::{Active, CreatedAt, LastActivatedAt, PageOpenRequest, PageOpenSet, PageOpenTarget};
use vmux_flex::prelude::*;
use vmux_manifest::command::CommandMessagePlugin;
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use super::command::LayoutRequestSet;

mod shell;
mod spawn;
#[cfg(test)]
mod tests;

pub struct WindowLayoutPlugin;

impl Plugin for WindowLayoutPlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_plugins((
            WindowShellPlugin,
            CommandMessagePlugin {
                registrations: &[
                    MinimizeWindowRequest::COMMAND_MESSAGE,
                    NewWindowRequest::COMMAND_MESSAGE,
                    CloseFocusedWindowRequest::COMMAND_MESSAGE,
                    ToggleFullscreenRequest::COMMAND_MESSAGE,
                ],
            },
        ))
        .add_message::<LauncherDismissRequest>()
        .add_message::<TabLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>()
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
                .after(OpenStartupPageSet),
        )
        .add_systems(
            PostUpdate,
            (fit_to_screen, persist, gap.before(LayoutSystems::Layout)),
        )
        .add_systems(
            Update,
            (focused, ApplyDeferred).chain().in_set(WindowFocusSet),
        )
        .add_systems(
            Update,
            spawn
                .in_set(TabLayoutSpawnSet)
                .after(LayoutRequestSet::Handle)
                .after(WindowShellSet)
                .before(OpenStartupPageSet)
                .before(PageOpenSet::ResolveTarget),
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
            world.spawn((
                Name::new("Window background"),
                WindowBackground(DEFAULT_WINDOW_BACKGROUND),
            ));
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
    mut changed: Populated<(Entity, &HostWindow, Option<&mut WindowHost>), Changed<HostWindow>>,
    mut commands: Commands,
) {
    for (entity, host, existing) in &mut changed {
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

#[vmux_manifest::command::command("minimize_window")]
#[derive(Message)]
struct MinimizeWindowRequest;

#[vmux_manifest::command::command("new_window")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewWindowRequest;

#[vmux_manifest::command::command("close_window")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloseFocusedWindowRequest;

#[vmux_manifest::command::command("toggle_fullscreen")]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToggleFullscreenRequest;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowFocusSet;

#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WindowShellSet;

#[derive(Asset, TypePath)]
pub struct WindowMaterial;

fn minimize_focused(
    mut reader: PopulatedMessageReader<MinimizeWindowRequest>,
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
    windows: Populated<
        (Entity, &Window, Has<PrimaryWindow>, Has<Active>),
        Without<vmux_contract::TuiWindow>,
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
        content: TabLayoutSpawnContent::default(),
        clear_pending_stack: false,
        focus: true,
        retire_tab: None,
    });
}

fn persist(
    If(settings): If<Single<&LayoutSettings, Changed<LayoutSettings>>>,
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
    let pad = settings.window.padding;
    let gap = crate::event::SIDE_SHEET_GAP_PX;
    let configured_width = crate::event::ClampedSideSheetWidth::from(settings.side_sheet.width).0;
    for (host, mut node) in &mut window_q {
        if transitions.contains(host.0) {
            continue;
        }
        let full_padding = hidden_windows.contains(host.0);
        node.padding = UiRect {
            top: Val::Px(if full_padding { pad } else { 0.0 }),
            left: Val::Px(if full_padding { pad } else { 0.0 }),
            right: Val::Px(pad),
            bottom: Val::Px(pad),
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
                node.right = Val::Px(pad);
                node.top = Val::Px(pad);
                node.bottom = Val::Px(pad);
            }
            SideSheetPosition::Bottom => {
                node.left = Val::Px(pad);
                node.right = Val::Px(pad);
                node.bottom = Val::Px(pad);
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
    mut main_column_q: Populated<(&ChildOf, &mut Node), With<MainColumn>>,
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
        let target = if pane_count > 1 { PANE_GAP_PX } else { 0.0 };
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
    mut roots: Populated<(&HostWindow, &mut Transform), With<VmuxWindow>>,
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

fn spawn(
    mut reader: PopulatedMessageReader<TabLayoutSpawnRequest>,
    mut page_open_requests: MessageWriter<PageOpenRequest>,
    spaces: Query<&EffectiveStartupUrl, With<Space>>,
    active_tabs: Query<(Entity, &ChildOf), (With<Tab>, With<Active>)>,
    transitions: Query<&Transition>,
    settings: Query<&LayoutSettings>,
    mut commands: Commands,
) {
    let gap_px = settings.iter().next().map_or(PANE_GAP_PX, |s| s.pane.gap);
    let gap = PaneSplitGaps::from((PaneSplitDirection::Row, gap_px));
    let split_node = Node {
        flex_grow: 1.0,
        flex_basis: Val::Px(0.0),
        min_height: Val::Px(0.0),
        column_gap: gap.column_gap,
        row_gap: gap.row_gap,
        ..Default::default()
    };
    for request in reader.read() {
        let Ok(startup_url) = spaces.get(request.space) else {
            continue;
        };
        let startup_dir = request
            .startup_dir
            .as_deref()
            .and_then(|d| d.canonicalize().ok().filter(|p| p.is_dir()))
            .and_then(|d| d.to_str().map(str::to_string));
        let now = CreatedAt(vmux_ecs::UnixMillis::now().0);
        let activated = if request.focus {
            LastActivatedAt(vmux_ecs::UnixMillis::now().0)
        } else {
            LastActivatedAt(0)
        };
        let tab = Tab {
            name: request.name.clone().unwrap_or_default(),
            startup_dir,
        };
        let tab_e = commands
            .spawn((TabBundle::default(), activated, now, ChildOf(request.space)))
            .insert(tab)
            .id();
        let split_root = commands
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
                HostWindow(request.primary_window),
                WindowHost(request.primary_window),
                Transform::default(),
                split_node.clone(),
                ChildOf(tab_e),
            ))
            .id();
        let leaf = commands
            .spawn((PaneBundle::default(), activated, ChildOf(split_root)))
            .id();
        let stack = commands
            .spawn((StackBundle::default(), activated, now, ChildOf(leaf)))
            .id();
        if let Some(retired) = request.retire_tab {
            let (mut visible, mut visited) = (retired, Vec::new());
            while !visited.contains(&visible) && visited.len() < 32 {
                visited.push(visible);
                let Ok(t) = transitions.get(visible) else {
                    break;
                };
                visible = t.outgoing;
            }
            let transition = Transition::from((visible, retired, transitions.get(retired).ok()));
            commands.entity(tab_e).insert(transition);
        } else if request.focus
            && let Some((prev, _)) = active_tabs
                .iter()
                .find(|(_, p)| p.parent() == request.space)
        {
            commands.entity(tab_e).insert(Transition::from(prev));
        }
        if let Some(prompt) = &request.content.pending_prompt {
            commands.entity(stack).insert(PendingPrompt(prompt.clone()));
        }
        let url = request
            .content
            .url
            .as_ref()
            .unwrap_or(&startup_url.0)
            .clone();
        page_open_requests.write(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            request_id: None,
        });
    }
}
