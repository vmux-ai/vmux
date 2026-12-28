use crate::host::{CommandBarRoute, LayoutPointerCapture};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::Window;
pub(crate) use command_bar::CommandBarWindowedFrame;
use command_bar::CommandBarWindowedSync;
pub(crate) use frame::{
    AllCorners, FocusRing, LayoutChildrenSet, NativeSurfaceSet, NativeSyncSet, PaneFrame,
    RepaintSet, WindowedFrameRect,
};
use frame::{
    CommandBarWindowedOpen, HiddenWebviewSizing, KeyboardTargetSet, RaisedWindowedFrame,
    RecordWindowedVisibility, SyncWindowedInteractivity, WindowedBrowser, WindowedBrowserItem,
    WindowedFrameTracked, WindowedFrameVisible, WindowedInteractivity,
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
use vmux_flex::prelude::{ComputedNode, LayoutSystems, Node, Visibility};
use vmux_page::webview::{WindowedPageFrames, WindowedPageRectInput};

mod command_bar;
mod frame;
mod layout;

pub(crate) struct PresentPlugin;

impl Plugin for PresentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NativeSelectionCommitted>()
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
                (sync_windowed_frames, cleanup_untracked_windowed_frames)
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
                    sync_windowed_frames,
                    cleanup_untracked_windowed_frames,
                    bevy_ecs::schedule::ApplyDeferred,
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

type LayoutKeyboardCapture = Or<(
    With<BookmarkTextInputActive>,
    With<BookmarkContextMenuActive>,
    With<CommandBarPanelActive>,
)>;

pub(crate) type LayoutKeyboardHost = (With<LayoutCef>, LayoutKeyboardCapture);

#[derive(bevy_ecs::system::SystemParam)]
struct VisibleWindowedFrameApplier<'w, 's> {
    browsers: NonSend<'w, Browsers>,
    commands: Commands<'w, 's>,
    settings: Query<'w, 's, &'static LayoutSettings>,
    clear_colors: Query<'w, 's, &'static WindowBackground>,
    frames: Query<'w, 's, &'static WindowedPageFrames>,
}

impl VisibleWindowedFrameApplier<'_, '_> {
    fn apply(
        &mut self,
        item: &WindowedBrowserItem<'_, '_>,
        (frame, logical, scale, layout_hidden, visible_pane_count): (
            WindowedFrameRect,
            PaneFrame,
            f32,
            bool,
            usize,
        ),
        ring: FocusRing,
        (window_capturing, presentation): (bool, PresentationLayer),
        (shown, blocked, force_raise, in_focused_window): (bool, bool, bool, bool),
        visible_frames: &mut Vec<WindowedFrameRect>,
    ) {
        let entity = item.entity;
        let became_visible = !item.was_visible;
        let browser_ready = self.browsers.windowed_view_ready(&entity);
        let was_raised = item.raised.is_some();
        let first_native_frame = browser_ready && !was_raised;
        let reveal = became_visible || (browser_ready && !was_raised);
        let key = (
            frame.left.round() as i32,
            frame.top.round() as i32,
            frame.width.round() as i32,
            frame.height.round() as i32,
            scale.to_bits(),
        );
        set_windowed_frame(
            &self.browsers,
            &entity,
            frame.left,
            frame.top,
            frame.width,
            frame.height,
            scale,
        );
        if reveal && shown {
            self.browsers.set_windowed_hidden(&entity, false);
        }
        self.commands
            .queue(SyncWindowedInteractivity::from((item, !blocked)));
        let z =
            HiddenWebviewSizing::z_position(window_capturing || item.transitioning, presentation);
        set_windowed_z_position(&self.browsers, &entity, z);
        let all_corners = layout_hidden || visible_pane_count > 1;
        let radius = self
            .settings
            .iter()
            .next()
            .map_or(LayoutSettings::default().radius, |settings| settings.radius)
            * scale;
        set_windowed_corner_radius(&self.browsers, &entity, radius, scale, all_corners);
        set_windowed_focus_ring(&self.browsers, &entity, ring.width, scale, ring.rgb);
        let mut cmds = self.commands.entity(entity);
        cmds.insert((
            logical,
            FocusRing {
                width: ring.width / scale,
                rgb: ring.rgb,
            },
            AllCorners(all_corners),
        ));
        set_agent_badge(&self.browsers, &entity, scale, None);
        let bg = self.clear_colors.single().copied().unwrap_or_default();
        set_windowed_corner_cover(
            &self.browsers,
            &entity,
            radius,
            scale,
            all_corners,
            [bg.0[0], bg.0[1], bg.0[2]],
        );
        if browser_ready {
            if shown && item.ready && !item.paint_ready {
                cmds.insert(SurfacePaintReady);
            }
            if shown && item.ready && !item.presentation_ready {
                cmds.insert(SurfacePresentationReady);
            }
            cmds.insert(RaisedWindowedFrame(key));
            if shown && (force_raise || became_visible || first_native_frame) {
                self.browsers.raise_windowed_to_front(&entity);
            }
            if reveal && shown {
                self.browsers.nudge_windowed_repaint(&entity);
            }
        }
        if (browser_ready || (item.hosted && item.ready && item.presentation_ready))
            && shown
            && in_focused_window
            && !blocked
        {
            visible_frames.push(frame);
        }
    }
}

fn sync_windowed_frames(
    mut applier: VisibleWindowedFrameApplier,
    added_hidden_windows: Query<(), Added<LayoutHidden>>,
    mut removed_hidden_windows: RemovedComponents<LayoutHidden>,
    focus: FocusedStack,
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
) {
    let removed_hidden = removed_hidden_windows.read().count() > 0;
    let force_raise = !added_hidden_windows.is_empty() || removed_hidden;
    let mut visible_frames = Vec::new();
    for item in &browser_q {
        let entity = item.entity;
        let parent = item.child_of.get();
        let (pane_entity, computed) = queries.pane_and_computed(parent, item.computed);
        let (tab, presentation) = (queries.tab_ancestor(parent), queries.presentation(parent));
        let renderable = HiddenWebviewSizing::is_renderable(
            computed.size,
            item.visibility,
            item.pending_reveal || item.transitioning,
        );
        if !renderable || presentation == PresentationLayer::Hidden {
            applier
                .commands
                .queue(SyncWindowedInteractivity::from((&item, false)));
            applier.commands.queue(RecordWindowedVisibility::from((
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
        let Some((frame, logical)) =
            HiddenWebviewSizing::windowed_frame(computed).and_then(|pane_frame| {
                let frame = WindowedFrameRect::from(WindowedPageRectInput {
                    pane: pane_frame,
                    header: header_frame,
                    visible_pane_count,
                });
                PaneFrame::from_windowed(frame, scale).map(|logical| (frame, logical))
            })
        else {
            applier.commands.queue(RecordWindowedVisibility::from((
                &item,
                shown,
                item.raised.is_some(),
                true,
            )));
            continue;
        };
        let url = item.page_meta.map(|meta| meta.url.as_str());
        let default_settings = LayoutSettings::default();
        let settings = applier.settings.iter().next().unwrap_or(&default_settings);
        let ring = FocusRing::from((
            parent,
            &*focus,
            visible_pane_count,
            focus.agent_in_pane(pane_entity),
            url,
            settings,
            scale,
        ));
        let window_capturing = host_window.is_some_and(|w| capturing.iter().any(|h| h.0 == w));
        applier.apply(
            &item,
            (
                frame,
                logical,
                scale,
                header_frame.is_none(),
                visible_pane_count,
            ),
            ring,
            (window_capturing, presentation),
            (
                shown,
                blocked,
                force_raise,
                host_window == focused_window.entity(),
            ),
            &mut visible_frames,
        );
        let was_raised = item.raised.is_some() || applier.browsers.windowed_view_ready(&entity);
        applier.commands.queue(RecordWindowedVisibility::from((
            &item, shown, was_raised, false,
        )));
    }
    if let Some(frames) = applier.frames.iter().next() {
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
    mut sync: CommandBarWindowedSync,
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
) {
    let Ok((
        entity,
        node,
        visibility,
        has_keyboard_target,
        is_windowed,
        shown_inline,
        was_open,
        host_window,
        native_size,
    )) = modal_q.single()
    else {
        sync.publish_route(false, None, 1.0);
        return;
    };
    let state = OverlayState::resolve(node.display, *visibility, has_keyboard_target, shown_inline);
    let (open, owns_input) = (state.is_shown(), !shown_inline && state.owns_input());
    let render_hidden =
        !shown_inline && CommandBarWindowedFrame::should_render_hidden(node.display, *visibility);
    if shown_inline || (!open && !render_hidden) {
        sync.publish_route(owns_input, None, 1.0);
        if is_windowed {
            sync.browsers.set_windowed_focus(&entity, false);
            sync.browsers.set_windowed_hidden(&entity, true);
        }
        sync.set_open(entity, was_open, false);
        return;
    }
    if !sync.browsers.has_browser(entity) {
        sync.publish_route(owns_input, None, 1.0);
        return;
    }
    let window_entity = host_window.map(|h| h.0).or(focused_window.entity());
    let Some(window) = window_entity.and_then(|entity| windows.get(entity).ok()) else {
        sync.publish_route(owns_input, None, 1.0);
        if is_windowed {
            sync.browsers.set_windowed_hidden(&entity, true);
        }
        return;
    };
    let scale = window.resolution.scale_factor();
    if !is_windowed {
        let frame = open
            .then_some(native_size)
            .flatten()
            .map(|s| CommandBarWindowedFrame {
                left_px: s.shell_left * scale,
                top_px: s.shell_top * scale,
                width_px: s.shell_width * scale,
                height_px: s.shell_height * scale,
            });
        sync.publish_route(owns_input, frame, scale);
        sync.set_open(entity, was_open, open);
        return;
    }
    let flags = (
        owns_input,
        render_hidden,
        was_open,
        native_size_changed.contains(entity),
    );
    sync.sync_view(entity, window, scale, flags, native_size);
}

#[cfg(test)]
mod tests;
