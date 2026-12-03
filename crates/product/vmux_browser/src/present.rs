use crate::host::LayoutPointerCapture;
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use bevy_cef::prelude::{BinIpcSurfaceGeneration, Browsers, WebviewSource, WebviewWindowed};
use command_bar::CommandBarPresentationPlugin;
pub(crate) use command_bar::CommandBarWindowedFrame;
pub(crate) use frame::{AllCorners, FocusRing, PaneFrame, WindowedFrameRect};
use frame::{FrameSyncMemory, HiddenWebviewSizing};
use layout::LayoutPresentationPlugin;
pub(crate) use layout::WindowFrameQueries;
use vmux_command::CommandBarPanelActive;
use vmux_ecs::overlay::WindowOverlay;
use vmux_ecs::page::PageReady;
use vmux_flex::prelude::{ComputedNode, LayoutSystems, Visibility};
use vmux_layout::active_pane::ActiveStack;
use vmux_layout::{
    Browser, LayoutCef, PendingWebviewReveal,
    bookmark::{BookmarkContextMenuActive, BookmarkTextInputActive},
    presentation::Layer as PresentationLayer,
};
use vmux_setting::AppSettings;

mod command_bar;
mod frame;
mod layout;

pub(crate) struct PresentPlugin;

impl Plugin for PresentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
            .add_plugins(crate::viewport::ViewportPlugin)
            .init_resource::<FrameSyncMemory>()
            .add_plugins((
                crate::layout_placement::LayoutPlacementPlugin,
                LayoutPresentationPlugin,
                CommandBarPresentationPlugin,
            ))
            .configure_sets(
                PostUpdate,
                (
                    KeyboardTargetSet,
                    LayoutChildrenSet,
                    crate::BrowserSystemSet::SyncWindowedFrames,
                    crate::BrowserSystemSet::SyncWindowedCommandBar,
                    RepaintSet,
                )
                    .chain()
                    .after(vmux_layout::presentation::StackMotionSet)
                    .after(LayoutSystems::Layout),
            )
            .configure_sets(
                PostUpdate,
                (
                    NativeSyncSet::Keyboard,
                    NativeSyncSet::LayoutChildren,
                    NativeSyncSet::WindowedFrames,
                )
                    .chain()
                    .in_set(vmux_layout::presentation::NativePresentationSet::Sync)
                    .run_if(on_message::<vmux_layout::presentation::NativeSelectionCommitted>),
            )
            .add_systems(
                PostUpdate,
                sync_windowed_frames.in_set(crate::BrowserSystemSet::SyncWindowedFrames),
            )
            .add_systems(PostUpdate, apply_repaint_nudge.in_set(RepaintSet))
            .add_systems(
                PostUpdate,
                show_infrastructure
                    .after(RepaintSet)
                    .after(crate::viewport::ViewportSet),
            )
            .add_systems(
                PostUpdate,
                (sync_windowed_frames, bevy::ecs::schedule::ApplyDeferred)
                    .chain()
                    .in_set(NativeSyncSet::WindowedFrames),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct KeyboardTargetSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum NativeSyncSet {
    Keyboard,
    LayoutChildren,
    WindowedFrames,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct RepaintSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct LayoutChildrenSet;

type LayoutKeyboardCapture = Or<(
    With<BookmarkTextInputActive>,
    With<BookmarkContextMenuActive>,
    With<CommandBarPanelActive>,
)>;

pub(crate) type LayoutKeyboardHost = (With<LayoutCef>, LayoutKeyboardCapture);

fn sync_windowed_frames(
    browsers: NonSend<Browsers>,
    settings: Res<AppSettings>,
    added_hidden_windows: Query<(), Added<vmux_layout::toggle::LayoutHidden>>,
    mut removed_hidden_windows: RemovedComponents<vmux_layout::toggle::LayoutHidden>,
    focus: vmux_layout::stack::FocusedStack,
    active_panes: vmux_layout::active_pane::ActivePaneQuery,
    clear_color: Res<vmux_layout::window::WindowBackground>,
    browser_q: Query<
        (
            Entity,
            &ComputedNode,
            &ChildOf,
            Option<&Visibility>,
            Has<PendingWebviewReveal>,
            Has<vmux_layout::hosted_page::SurfaceBlocked>,
            Has<vmux_ecs::PageTransition>,
            Has<PageReady>,
            Has<vmux_layout::hosted_page::SurfacePaintReady>,
            Has<vmux_layout::hosted_page::SurfacePresentationReady>,
            Has<crate::HostedPageLifecycle>,
            Option<&BinIpcSurfaceGeneration>,
        ),
        (
            With<Browser>,
            With<WebviewWindowed>,
            Without<LayoutCef>,
            Without<WindowOverlay>,
        ),
    >,
    queries: WindowFrameQueries,
    mut memory: ResMut<FrameSyncMemory>,
    focused_window: vmux_layout::window::FocusedWindow,
    capturing: Query<(), (With<LayoutCef>, LayoutPointerCapture)>,
    mut commands: Commands,
) {
    let hidden_window_removed = removed_hidden_windows.read().count() > 0;
    let force_raise = !added_hidden_windows.is_empty() || hidden_window_removed;
    let mut hidden = Vec::new();
    let mut visible = Vec::new();
    memory.visible_frames.clear();
    for (
        entity,
        self_computed,
        child_of,
        visibility,
        pending_reveal,
        surface_blocked,
        transitioning,
        ready,
        paint_ready,
        presentation_ready,
        hosted,
        generation,
    ) in &browser_q
    {
        let parent = child_of.get();
        let (pane_entity, computed) = queries.pane_and_computed(parent, self_computed);
        let tab = queries.tab_ancestor(parent);
        let presentation = queries.presentation(parent);
        let stack_active = matches!(
            presentation,
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        let renderable = HiddenWebviewSizing::is_renderable(
            computed.size,
            visibility,
            pending_reveal || transitioning,
        );
        if !windowed_page_is_visible(
            renderable,
            presentation.visible(),
            stack_active,
            presentation == PresentationLayer::Retained,
        ) {
            memory.sync_interactivity(&browsers, entity, generation, false);
            commands
                .entity(entity)
                .remove::<(PaneFrame, FocusRing, AllCorners)>();
            hidden.push(entity);
            continue;
        }
        let shown = !pending_reveal;
        let blocked = surface_blocked || transitioning || !shown || !presentation.interactive();
        if shown {
            visible.push(entity);
        } else {
            hidden.push(entity);
        }
        let host_window = queries.hierarchy.get(entity);
        let header_frame = queries.header_frame(host_window);
        let visible_pane_count = queries.visible_pane_count(tab);
        let scale = computed.scale();
        let Some((frame, logical)) =
            WindowedFrameRect::from_node(computed).and_then(|pane_frame| {
                let frame =
                    WindowedFrameRect::for_page(pane_frame, header_frame, visible_pane_count);
                PaneFrame::from_windowed(frame, scale).map(|logical| (frame, logical))
            })
        else {
            commands
                .entity(entity)
                .remove::<(PaneFrame, FocusRing, AllCorners)>();
            continue;
        };
        apply_visible_windowed_frame(
            &browsers,
            &settings,
            &clear_color,
            &mut memory,
            (entity, parent),
            (frame, logical, scale),
            (header_frame.is_none(), visible_pane_count),
            (&focus, active_panes.agent_in_pane(pane_entity)),
            (!capturing.is_empty() || transitioning, presentation),
            generation,
            (shown, blocked, force_raise),
            (ready, paint_ready, presentation_ready, hosted),
            host_window == focused_window.entity(),
            &mut commands,
        );
    }
    let removed = memory.finalize_windowed_pass(&browsers, visible, hidden);
    for entity in removed {
        commands
            .entity(entity)
            .try_remove::<(PaneFrame, FocusRing, AllCorners)>();
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_visible_windowed_frame(
    browsers: &Browsers,
    settings: &AppSettings,
    clear_color: &vmux_layout::window::WindowBackground,
    memory: &mut FrameSyncMemory,
    entities: (Entity, Entity),
    geometry: (WindowedFrameRect, PaneFrame, f32),
    layout_info: (bool, usize),
    focus_info: (&ActiveStack, Option<(&str, ActiveStack)>),
    z_info: (bool, PresentationLayer),
    generation: Option<&BinIpcSurfaceGeneration>,
    visibility: (bool, bool, bool),
    readiness: (bool, bool, bool, bool),
    in_focused_window: bool,
    commands: &mut Commands,
) {
    let (entity, parent) = entities;
    let (frame, logical, scale) = geometry;
    let (layout_hidden, visible_pane_count) = layout_info;
    let (focus, agent) = focus_info;
    let (capture_or_transition, presentation) = z_info;
    let (shown, blocked, force_raise) = visibility;
    let (ready, paint_ready, presentation_ready, hosted) = readiness;
    let became_visible = !memory.visible_pages.contains(&entity);
    let browser_ready = browsers.windowed_view_ready(&entity);
    let was_raised = memory.raised_frame.contains_key(&entity);
    let first_native_frame = browser_ready && !was_raised;
    let reveal = windowed_page_needs_reveal(became_visible, browser_ready, was_raised);
    let key = (
        frame.left.round() as i32,
        frame.top.round() as i32,
        frame.width.round() as i32,
        frame.height.round() as i32,
        scale.to_bits(),
    );
    if !browser_ready || memory.raised_frame.get(&entity) != Some(&key) {
        browsers.set_windowed_frame(
            &entity,
            frame.left,
            frame.top,
            frame.width,
            frame.height,
            scale,
        );
    }
    if reveal && shown {
        browsers.set_windowed_hidden(&entity, false);
    }
    memory.sync_interactivity(browsers, entity, generation, !blocked);
    browsers.set_windowed_z_position(
        &entity,
        windowed_page_z_position(capture_or_transition, presentation),
    );
    let all_corners = WindowedFrameRect::all_corners(layout_hidden, visible_pane_count);
    browsers.set_windowed_corner_radius(
        &entity,
        settings.layout.radius * scale,
        scale,
        all_corners,
    );
    let (focus_ring_width, focus_ring_rgb) =
        FocusRing::windowed_for(parent, focus, visible_pane_count, agent, settings, scale);
    browsers.set_windowed_focus_ring(&entity, focus_ring_width, scale, focus_ring_rgb);
    commands.entity(entity).insert((
        logical,
        FocusRing {
            width: focus_ring_width / scale,
            rgb: focus_ring_rgb,
        },
        AllCorners(all_corners),
    ));
    browsers.set_agent_badge(&entity, scale, None);
    let cover_rgb = clear_color.0.to_srgba();
    browsers.set_windowed_corner_cover(
        &entity,
        settings.layout.radius * scale,
        scale,
        all_corners,
        [cover_rgb.red, cover_rgb.green, cover_rgb.blue],
    );
    if browser_ready {
        if shown && ready && !paint_ready {
            commands
                .entity(entity)
                .insert(vmux_layout::hosted_page::SurfacePaintReady);
        }
        if shown && ready && !presentation_ready {
            commands
                .entity(entity)
                .insert(vmux_layout::hosted_page::SurfacePresentationReady);
        }
        memory.raised_frame.insert(entity, key);
        if shown && (force_raise || became_visible || first_native_frame) {
            browsers.raise_windowed_to_front(&entity);
        }
        if reveal && shown {
            browsers.nudge_windowed_repaint(&entity);
        }
    }
    if (browser_ready || (hosted && ready && presentation_ready))
        && shown
        && in_focused_window
        && !blocked
    {
        memory.visible_frames.push(frame);
    }
}

fn windowed_page_needs_reveal(became_visible: bool, browser_ready: bool, was_raised: bool) -> bool {
    became_visible || (browser_ready && !was_raised)
}

fn windowed_page_is_visible(
    renderable: bool,
    tab_active: bool,
    stack_active: bool,
    stack_previous: bool,
) -> bool {
    renderable && tab_active && (stack_active || stack_previous)
}

fn windowed_page_z_position(layout_captures_pointer: bool, presentation: PresentationLayer) -> f64 {
    if layout_captures_pointer {
        return 0.0;
    }
    match presentation {
        PresentationLayer::Retained => 600.0,
        PresentationLayer::Incoming => 400.0,
        PresentationLayer::Current => 500.0,
        PresentationLayer::Hidden => 0.0,
    }
}

fn apply_repaint_nudge(browsers: NonSend<Browsers>, ready: Query<Entity, Changed<PageReady>>) {
    for entity in &ready {
        browsers.nudge_windowed_repaint(&entity);
    }
}

fn show_infrastructure(
    browsers: Option<NonSend<Browsers>>,
    webviews: Query<
        (Entity, &Visibility),
        (
            With<crate::InfrastructureWebview>,
            With<WebviewSource>,
            Without<WebviewWindowed>,
        ),
    >,
) {
    let Some(browsers) = browsers else {
        return;
    };
    for (entity, visibility) in &webviews {
        if matches!(visibility, Visibility::Hidden) {
            browsers.set_osr_hidden(&entity);
        } else {
            browsers.set_osr_not_hidden(&entity);
        }
    }
}

#[cfg(test)]
mod tests;
