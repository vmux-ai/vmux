use crate::host::{CommandBarRoute, LayoutPointerCapture};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use bevy_ecs::relationship::Relationship;
use bevy_window::Window;
pub(crate) use command_bar::CommandBarWindowedFrame;
use command_bar::SyncCommandBarWindowed;
pub(crate) use frame::{
    AllCorners, FocusRing, LayoutChildrenSet, NativeSurfaceSet, NativeSyncSet, PaneFrame,
    RepaintSet, WindowedFrameRect,
};
use frame::{
    CommandBarWindowedOpen, KeyboardTargetSet, RaisedWindowedFrame, RecordWindowedVisibility,
    SyncWindowedInteractivity, WindowedBrowser, WindowedFrameTracked, WindowedFrameVisible,
    WindowedInteractivity,
};
use layout::LayoutPresentationPlugin;
pub(crate) use layout::WindowFrameQueries;
use vmux_cef::prelude::{
    Browsers, HostWindow, WebviewSource, WebviewWindowed, set_agent_badge, set_osr_hidden,
    set_osr_not_hidden, set_windowed_corner_cover, set_windowed_corner_radius,
    set_windowed_focus_ring, set_windowed_frame, set_windowed_z_position,
};
use vmux_contract::bookmark::{BookmarkContextMenuActive, BookmarkTextInputActive};
use vmux_contract::command_bar::{CommandBar, CommandBarNativeSize, CommandBarPanelActive};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::surface::{
    Browser, LayoutCef, SurfacePaintReady, SurfacePresentationReady,
};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_contract::layout::window::FocusedWindow;
use vmux_contract::layout::{
    LayoutHidden, LayoutSettings, NativeSelectionCommitted, WindowBackground,
};
use vmux_contract::overlay::{OverlayShownInline, OverlayState, WindowOverlay};
use vmux_ecs::KeyboardOwner;
use vmux_ecs::page::PageReady;
use vmux_flex::prelude::{ComputedNode, Display, LayoutSystems, Node, Visibility};
use vmux_page::webview::{WindowedPageFrames, WindowedPageRectInput};

mod command_bar;
mod frame;
mod layout;

pub(crate) struct PresentPlugin;

impl Plugin for PresentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NativeSelectionCommitted>()
            .add_message::<WindowedFramePlan>()
            .add_plugins(crate::viewport::ViewportPlugin)
            .add_plugins((
                crate::layout_placement::LayoutPlacementPlugin,
                LayoutPresentationPlugin,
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
                    .after(vmux_ecs::LayoutSet::StackMotion)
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
                    .in_set(vmux_ecs::NativePresentationSet::Sync)
                    .run_if(on_message::<NativeSelectionCommitted>),
            )
            .configure_sets(
                PostUpdate,
                NativeSurfaceSet::Place.in_set(vmux_ecs::NativePresentationSet::Place),
            )
            .configure_sets(
                PostUpdate,
                NativeSurfaceSet::Finalize.in_set(vmux_ecs::NativePresentationSet::Finalize),
            )
            .add_systems(
                PostUpdate,
                (
                    plan_windowed_frames,
                    apply_windowed_frames,
                    cleanup_untracked_windowed_frames,
                )
                    .chain()
                    .in_set(crate::BrowserSystemSet::SyncWindowedFrames),
            )
            .add_systems(
                PostUpdate,
                sync_command_bar.in_set(crate::BrowserSystemSet::SyncWindowedCommandBar),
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
                (
                    plan_windowed_frames,
                    apply_windowed_frames,
                    cleanup_untracked_windowed_frames,
                    ApplyDeferred,
                )
                    .chain()
                    .in_set(NativeSyncSet::WindowedFrames),
            );
        if app
            .world_mut()
            .query_filtered::<Entity, With<WindowedPageFrames>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Windowed page frames"),
                WindowedPageFrames::default(),
            ));
        }
        let world = app.world_mut();
        if world
            .query::<&CommandBarRoute>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Command bar route"), CommandBarRoute::default()));
        }
    }
}

#[derive(QueryFilter)]
pub(crate) struct LayoutKeyboardHost {
    _layout_cef: With<LayoutCef>,
    _active: Or<(
        With<BookmarkTextInputActive>,
        With<BookmarkContextMenuActive>,
        With<CommandBarPanelActive>,
    )>,
}

#[derive(Message, Clone, Copy)]
struct WindowedFramePlan {
    entity: Entity,
    parent: Entity,
    pane_entity: Entity,
    frame: WindowedFrameRect,
    logical: PaneFrame,
    scale: f32,
    layout_hidden: bool,
    visible_pane_count: usize,
    window_capturing: bool,
    presentation: PresentationLayer,
    shown: bool,
    blocked: bool,
    force_raise: bool,
    in_focused_window: bool,
}

fn plan_windowed_frames(
    added_hidden_windows: Query<(), Added<LayoutHidden>>,
    mut removed_hidden_windows: RemovedComponents<LayoutHidden>,
    browser_q: Query<
        WindowedBrowser,
        (
            With<Browser>,
            With<WebviewWindowed>,
            Without<LayoutCef>,
            Without<WindowOverlay>,
        ),
    >,
    queries: WindowFrameQueries,
    focused_window: FocusedWindow,
    capturing: Query<&HostWindow, (With<LayoutCef>, LayoutPointerCapture)>,
    mut plans: MessageWriter<WindowedFramePlan>,
    mut commands: Commands,
) {
    let removed_hidden = removed_hidden_windows.read().count() > 0;
    let force_raise = !added_hidden_windows.is_empty() || removed_hidden;
    for item in &browser_q {
        let entity = item.entity;
        let parent = item.child_of.get();
        let (pane_entity, computed) = queries.pane_and_computed(parent, item.computed);
        let (tab, presentation) = (queries.tab_ancestor(parent), queries.presentation(parent));
        let renderable = (item.pending_reveal
            || item.transitioning
            || !matches!(item.visibility, Some(Visibility::Hidden)))
            && computed.size.x > 0.0
            && computed.size.y > 0.0;
        if !renderable || presentation == PresentationLayer::Hidden {
            commands.queue(SyncWindowedInteractivity::from((&item, false)));
            commands.queue(RecordWindowedVisibility::from((
                &item,
                false,
                item.raised.is_some(),
                true,
            )));
            continue;
        }
        let shown = !item.pending_reveal;
        let blocked = item.surface_blocked
            || item.transitioning
            || !shown
            || presentation != PresentationLayer::Current;
        let host_window = queries.hierarchy.get(entity);
        let header_frame = queries.header_frame(host_window);
        let visible_pane_count = queries.visible_pane_count(tab);
        let scale = vmux_flex::NodeRect::from(computed).scale();
        let Some((frame, logical)) = queries.windowed_frame(computed).and_then(|pane_frame| {
            let frame = WindowedFrameRect::from(WindowedPageRectInput {
                pane: pane_frame,
                header: header_frame,
                visible_pane_count,
            });
            PaneFrame::try_from((frame, scale))
                .ok()
                .map(|logical| (frame, logical))
        }) else {
            commands.queue(RecordWindowedVisibility::from((
                &item,
                shown,
                item.raised.is_some(),
                true,
            )));
            continue;
        };
        let window_capturing = host_window.is_some_and(|w| capturing.iter().any(|h| h.0 == w));
        plans.write(WindowedFramePlan {
            entity,
            parent,
            pane_entity,
            frame,
            logical,
            scale,
            layout_hidden: header_frame.is_none(),
            visible_pane_count,
            window_capturing,
            presentation,
            shown,
            blocked,
            force_raise,
            in_focused_window: host_window == focused_window.entity(),
        });
    }
}

fn apply_windowed_frames(
    mut plans: MessageReader<WindowedFramePlan>,
    browsers: NonSend<Browsers>,
    focus: FocusedStack,
    settings_q: Query<&LayoutSettings>,
    clear_colors: Query<&WindowBackground>,
    frames: Query<&WindowedPageFrames>,
    browser_q: Query<
        WindowedBrowser,
        (
            With<Browser>,
            With<WebviewWindowed>,
            Without<LayoutCef>,
            Without<WindowOverlay>,
        ),
    >,
    mut commands: Commands,
) {
    let mut visible_frames = Vec::new();
    let default_settings = LayoutSettings::default();
    let settings = settings_q.iter().next().unwrap_or(&default_settings);
    let bg = clear_colors.single().copied().unwrap_or_default();
    for plan in plans.read() {
        let Ok(item) = browser_q.get(plan.entity) else {
            continue;
        };
        let entity = item.entity;
        let (f, s) = (plan.frame, plan.scale);
        let url = item.page_meta.map(|meta| meta.url.as_str());
        let ring = FocusRing::from((
            plan.parent,
            &*focus,
            plan.visible_pane_count,
            focus.agent_in_pane(plan.pane_entity),
            url,
            settings,
            s,
        ));
        let became_visible = !item.was_visible;
        let browser_ready = browsers.windowed_view_ready(&entity);
        let was_raised = item.raised.is_some();
        let first_native_frame = browser_ready && !was_raised;
        let reveal = became_visible || first_native_frame;
        let key = (
            f.left.round() as i32,
            f.top.round() as i32,
            f.width.round() as i32,
            f.height.round() as i32,
            s.to_bits(),
        );
        set_windowed_frame(&browsers, &entity, f.left, f.top, f.width, f.height, s);
        if reveal && plan.shown {
            browsers.set_windowed_hidden(&entity, false);
        }
        commands.queue(SyncWindowedInteractivity::from((&item, !plan.blocked)));
        let z = match (
            plan.window_capturing || item.transitioning,
            plan.presentation,
        ) {
            (true, _) | (false, PresentationLayer::Hidden) => 0.0,
            (false, PresentationLayer::Retained) => 600.0,
            (false, PresentationLayer::Incoming) => 400.0,
            (false, PresentationLayer::Current) => 500.0,
        };
        set_windowed_z_position(&browsers, &entity, z);
        let all_corners = plan.layout_hidden || plan.visible_pane_count > 1;
        let radius = settings.radius * s;
        set_windowed_corner_radius(&browsers, &entity, radius, s, all_corners);
        set_windowed_focus_ring(&browsers, &entity, ring.width, s, ring.rgb);
        set_agent_badge(&browsers, &entity, s, None);
        let cover = [bg.0[0], bg.0[1], bg.0[2]];
        set_windowed_corner_cover(&browsers, &entity, radius, s, all_corners, cover);
        let mut cmds = commands.entity(entity);
        cmds.insert((
            plan.logical,
            FocusRing {
                width: ring.width / s,
                rgb: ring.rgb,
            },
            AllCorners(all_corners),
        ));
        if browser_ready {
            if plan.shown && item.ready && !item.paint_ready {
                cmds.insert(SurfacePaintReady);
            }
            if plan.shown && item.ready && !item.presentation_ready {
                cmds.insert(SurfacePresentationReady);
            }
            cmds.insert(RaisedWindowedFrame(key));
            if plan.shown && (plan.force_raise || became_visible || first_native_frame) {
                browsers.raise_windowed_to_front(&entity);
            }
            if reveal && plan.shown {
                browsers.nudge_windowed_repaint(&entity);
            }
        }
        let can_expose = browser_ready || (item.hosted && item.ready && item.presentation_ready);
        if can_expose && plan.shown && plan.in_focused_window && !plan.blocked {
            visible_frames.push(f);
        }
        commands.queue(RecordWindowedVisibility::from((
            &item,
            plan.shown,
            was_raised || browser_ready,
            false,
        )));
    }
    if let Some(frames) = frames.iter().next() {
        frames.0.0.send_replace(visible_frames);
    }
}

fn cleanup_untracked_windowed_frames(
    tracked_q: Populated<Entity, With<WindowedFrameTracked>>,
    windowed_q: Query<
        (),
        (
            With<Browser>,
            With<WebviewWindowed>,
            With<ComputedNode>,
            With<ChildOf>,
            Without<LayoutCef>,
            Without<WindowOverlay>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &tracked_q {
        if !windowed_q.contains(entity) {
            commands.entity(entity).try_remove::<(
                PaneFrame,
                FocusRing,
                AllCorners,
                RaisedWindowedFrame,
                WindowedInteractivity,
                WindowedFrameVisible,
                WindowedFrameTracked,
            )>();
        }
    }
}

fn apply_repaint_nudge(browsers: NonSend<Browsers>, ready: Populated<Entity, Changed<PageReady>>) {
    for entity in &ready {
        browsers.nudge_windowed_repaint(&entity);
    }
}

fn show_infrastructure(
    If(browsers): If<NonSend<Browsers>>,
    webviews: Populated<
        (Entity, &Visibility),
        (
            With<crate::InfrastructureWebview>,
            With<WebviewSource>,
            Without<WebviewWindowed>,
        ),
    >,
) {
    for (entity, visibility) in &webviews {
        if matches!(visibility, Visibility::Hidden) {
            set_osr_hidden(&browsers, &entity);
        } else {
            set_osr_not_hidden(&browsers, &entity);
        }
    }
}

fn sync_command_bar(
    browsers: NonSend<Browsers>,
    mut route: Query<&mut CommandBarRoute>,
    modal_q: Query<
        (
            Entity,
            &Node,
            &Visibility,
            Has<KeyboardOwner>,
            Has<WebviewWindowed>,
            Has<OverlayShownInline>,
            Has<CommandBarWindowedOpen>,
            Option<&HostWindow>,
            Option<&CommandBarNativeSize>,
        ),
        (With<WindowOverlay>, With<CommandBar>),
    >,
    native_size_changed: Query<(), Changed<CommandBarNativeSize>>,
    windows: Query<&Window>,
    focused_window: FocusedWindow,
    mut commands: Commands,
) {
    let Ok((entity, node, visibility, has_kb, is_windowed, inline, was_open, host, native_size)) =
        modal_q.single()
    else {
        if let Ok(mut route) = route.single_mut() {
            *route = CommandBarRoute::from((&*route, false, None, 1.0));
        }
        return;
    };
    let state = OverlayState::from((node.display, *visibility, has_kb, inline));
    let (open, owns_input) = (
        state == OverlayState::Shown,
        !inline && state != OverlayState::Closed,
    );
    let hidden = !inline && node.display != Display::None && *visibility == Visibility::Hidden;
    let (mut next_frame, mut next_scale, mut next_open) = (None, 1.0, None);
    if inline || (!open && !hidden) {
        if is_windowed {
            browsers.set_windowed_focus(&entity, false);
            browsers.set_windowed_hidden(&entity, true);
        }
        next_open = Some(false);
    } else if browsers.has_browser(entity) {
        let win_e = host.map(|h| h.0).or(focused_window.entity());
        if let Some(window) = win_e.and_then(|e| windows.get(e).ok()) {
            let scale = window.resolution.scale_factor();
            if is_windowed {
                commands.queue(SyncCommandBarWindowed {
                    entity,
                    size_px: (
                        window.resolution.physical_width() as f32,
                        window.resolution.physical_height() as f32,
                    ),
                    scale,
                    measured: native_size.map(|s| (s.shell_width, s.shell_height)),
                    owns_input,
                    render_hidden: hidden,
                    was_open,
                    size_changed: native_size_changed.contains(entity),
                });
                return;
            }
            next_scale = scale;
            next_frame = open
                .then_some(native_size)
                .flatten()
                .map(|s| CommandBarWindowedFrame::from((s, scale)));
            next_open = Some(open);
        } else if is_windowed {
            browsers.set_windowed_hidden(&entity, true);
        }
    }
    if let Ok(mut route) = route.single_mut() {
        *route = CommandBarRoute::from((&*route, owns_input, next_frame, next_scale));
    }
    if let Some(open) = next_open {
        if open && !was_open {
            commands.entity(entity).insert(CommandBarWindowedOpen);
        } else if !open && was_open {
            commands.entity(entity).remove::<CommandBarWindowedOpen>();
        }
    }
}

#[cfg(test)]
mod tests;
