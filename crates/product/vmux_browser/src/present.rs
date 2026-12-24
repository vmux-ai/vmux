use crate::host::LayoutPointerCapture;
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use bevy_cef::prelude::{BinIpcSurfaceGeneration, Browsers, WebviewSource, WebviewWindowed};
use command_bar::CommandBarPresentationPlugin;
pub(crate) use command_bar::CommandBarWindowedFrame;
pub(crate) use frame::{AllCorners, FocusRing, PaneFrame, WindowedFrameRect};
use frame::{
    HiddenWebviewSizing, RaisedWindowedFrame, WindowedFrameTracked, WindowedFrameVisible,
    WindowedInteractivity,
};
use layout::LayoutPresentationPlugin;
pub(crate) use layout::WindowFrameQueries;
use vmux_command::CommandBarPanelActive;
use vmux_ecs::bookmark::{BookmarkContextMenuActive, BookmarkTextInputActive};
use vmux_ecs::overlay::WindowOverlay;
use vmux_ecs::page::PageReady;
use vmux_flex::prelude::{ComputedNode, LayoutSystems, Visibility};
use vmux_layout::settings::LayoutSettings;
use vmux_layout::{
    Browser, LayoutCef, PendingWebviewReveal, presentation::Layer as PresentationLayer,
};
use vmux_webview::WindowedPageFrames;

mod command_bar;
mod frame;
mod layout;

pub(crate) struct PresentPlugin;

impl Plugin for PresentPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowedPageFrames>()
            .add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
            .add_plugins(crate::viewport::ViewportPlugin)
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
                    .run_if(on_message::<vmux_layout::presentation::NativeSelectionCommitted>),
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
                    bevy::ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(NativeSyncSet::WindowedFrames),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct KeyboardTargetSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NativeSyncSet {
    Keyboard,
    LayoutChildren,
    WindowedFrames,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum NativeSurfaceSet {
    Place,
    Finalize,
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

#[derive(bevy::ecs::system::SystemParam)]
struct WindowedFrameTracker<'w, 's> {
    browsers: NonSend<'w, Browsers>,
    commands: Commands<'w, 's>,
}

impl WindowedFrameTracker<'_, '_> {
    fn clear_frame(&mut self, entity: Entity) {
        self.commands
            .entity(entity)
            .remove::<(PaneFrame, FocusRing, AllCorners)>();
    }

    fn sync_interactivity(
        &mut self,
        entity: Entity,
        current: Option<&WindowedInteractivity>,
        generation: Option<&BinIpcSurfaceGeneration>,
        interactive: bool,
    ) {
        let next = WindowedInteractivity {
            generation: generation.map_or(0, |generation| generation.0),
            interactive,
        };
        if current == Some(&next) {
            return;
        }
        self.browsers.set_windowed_interactive(&entity, interactive);
        self.commands.entity(entity).insert(next);
    }

    fn mark_hidden(
        &mut self,
        entity: Entity,
        was_visible: bool,
        was_raised: bool,
        was_tracked: bool,
    ) {
        if HiddenWebviewSizing::should_hide_windowed(was_visible, was_raised, !was_tracked) {
            self.browsers.set_windowed_hidden(&entity, true);
        }
        if was_visible {
            self.commands
                .entity(entity)
                .remove::<WindowedFrameVisible>();
        }
        if !was_tracked {
            self.commands.entity(entity).insert(WindowedFrameTracked);
        }
    }

    fn record_visibility(
        &mut self,
        entity: Entity,
        shown: bool,
        was_visible: bool,
        was_raised: bool,
        was_tracked: bool,
    ) {
        if shown {
            if !was_visible {
                self.commands.entity(entity).insert(WindowedFrameVisible);
            }
            if !was_tracked {
                self.commands.entity(entity).insert(WindowedFrameTracked);
            }
        } else {
            self.mark_hidden(entity, was_visible, was_raised, was_tracked);
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct VisibleWindowedFrameApplier<'w, 's> {
    tracker: WindowedFrameTracker<'w, 's>,
    settings: Res<'w, LayoutSettings>,
    clear_color: Res<'w, vmux_layout::window::WindowBackground>,
    frames: Option<Res<'w, WindowedPageFrames>>,
}

impl VisibleWindowedFrameApplier<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        entity: Entity,
        (frame, logical, scale): (WindowedFrameRect, PaneFrame, f32),
        (layout_hidden, visible_pane_count): (bool, usize),
        (focus_ring_width, focus_ring_rgb): (f32, [f32; 3]),
        (capture_or_transition, presentation): (bool, PresentationLayer),
        (raised, interactivity, was_visible): (
            Option<&RaisedWindowedFrame>,
            Option<&WindowedInteractivity>,
            bool,
        ),
        generation: Option<&BinIpcSurfaceGeneration>,
        (shown, blocked, force_raise): (bool, bool, bool),
        (ready, paint_ready, presentation_ready, hosted): (bool, bool, bool, bool),
        in_focused_window: bool,
        visible_frames: &mut Vec<WindowedFrameRect>,
    ) {
        let became_visible = !was_visible;
        let browser_ready = self.tracker.browsers.windowed_view_ready(&entity);
        let was_raised = raised.is_some();
        let first_native_frame = browser_ready && !was_raised;
        let reveal = WindowedFrameRect::needs_reveal(became_visible, browser_ready, was_raised);
        let key = (
            frame.left.round() as i32,
            frame.top.round() as i32,
            frame.width.round() as i32,
            frame.height.round() as i32,
            scale.to_bits(),
        );
        let b = &self.tracker.browsers;
        b.set_windowed_frame(
            &entity,
            frame.left,
            frame.top,
            frame.width,
            frame.height,
            scale,
        );
        if reveal && shown {
            b.set_windowed_hidden(&entity, false);
        }
        self.tracker
            .sync_interactivity(entity, interactivity, generation, !blocked);
        let b = &self.tracker.browsers;
        let z = HiddenWebviewSizing::z_position(capture_or_transition, presentation);
        b.set_windowed_z_position(&entity, z);
        let all_corners = WindowedFrameRect::all_corners(layout_hidden, visible_pane_count);
        let radius = self.settings.radius * scale;
        b.set_windowed_corner_radius(&entity, radius, scale, all_corners);
        b.set_windowed_focus_ring(&entity, focus_ring_width, scale, focus_ring_rgb);
        let mut cmds = self.tracker.commands.entity(entity);
        cmds.insert((
            logical,
            FocusRing {
                width: focus_ring_width / scale,
                rgb: focus_ring_rgb,
            },
            AllCorners(all_corners),
        ));
        b.set_agent_badge(&entity, scale, None);
        let c = self.clear_color.0.to_srgba();
        b.set_windowed_corner_cover(
            &entity,
            radius,
            scale,
            all_corners,
            [c.red, c.green, c.blue],
        );
        if browser_ready {
            if shown && ready && !paint_ready {
                cmds.insert(vmux_layout::hosted_page::SurfacePaintReady);
            }
            if shown && ready && !presentation_ready {
                cmds.insert(vmux_layout::hosted_page::SurfacePresentationReady);
            }
            cmds.insert(RaisedWindowedFrame(key));
            if shown && (force_raise || became_visible || first_native_frame) {
                b.raise_windowed_to_front(&entity);
            }
            if reveal && shown {
                b.nudge_windowed_repaint(&entity);
            }
        }
        if (browser_ready || (hosted && ready && presentation_ready))
            && shown
            && in_focused_window
            && !blocked
        {
            visible_frames.push(frame);
        }
    }
}

#[derive(bevy::ecs::query::QueryData)]
struct WindowedBrowser {
    entity: Entity,
    computed: &'static ComputedNode,
    child_of: &'static ChildOf,
    visibility: Option<&'static Visibility>,
    pending_reveal: Has<PendingWebviewReveal>,
    surface_blocked: Has<vmux_layout::hosted_page::SurfaceBlocked>,
    transitioning: Has<vmux_ecs::PageTransition>,
    ready: Has<PageReady>,
    paint_ready: Has<vmux_layout::hosted_page::SurfacePaintReady>,
    presentation_ready: Has<vmux_layout::hosted_page::SurfacePresentationReady>,
    hosted: Has<crate::HostedPageLifecycle>,
    raised: Option<&'static RaisedWindowedFrame>,
    interactivity: Option<&'static WindowedInteractivity>,
    was_visible: Has<WindowedFrameVisible>,
    was_tracked: Has<WindowedFrameTracked>,
    generation: Option<&'static BinIpcSurfaceGeneration>,
    page_meta: Option<&'static vmux_ecs::PageMetadata>,
}

fn sync_windowed_frames(
    mut applier: VisibleWindowedFrameApplier,
    added_hidden_windows: Query<(), Added<vmux_layout::toggle::LayoutHidden>>,
    mut removed_hidden_windows: RemovedComponents<vmux_layout::toggle::LayoutHidden>,
    rings: frame::FocusRingResolver,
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
    focused_window: vmux_layout::window::FocusedWindow,
    capturing: Query<&bevy_cef::prelude::HostWindow, (With<LayoutCef>, LayoutPointerCapture)>,
) {
    let removed_hidden = removed_hidden_windows.read().count() > 0;
    let force_raise = !added_hidden_windows.is_empty() || removed_hidden;
    let mut visible_frames = Vec::new();
    for item in &browser_q {
        let entity = item.entity;
        let parent = item.child_of.get();
        let (pane_entity, computed) = queries.pane_and_computed(parent, item.computed);
        let (tab, presentation) = (queries.tab_ancestor(parent), queries.presentation(parent));
        let stack_active = matches!(
            presentation,
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        let renderable = HiddenWebviewSizing::is_renderable(
            computed.size,
            item.visibility,
            item.pending_reveal || item.transitioning,
        );
        let layer = vmux_layout::presentation::LayerOps(presentation);
        if !WindowedFrameRect::is_visible(
            renderable,
            layer.visible(),
            stack_active,
            presentation == PresentationLayer::Retained,
        ) {
            applier
                .tracker
                .sync_interactivity(entity, item.interactivity, item.generation, false);
            applier.tracker.clear_frame(entity);
            applier.tracker.mark_hidden(
                entity,
                item.was_visible,
                item.raised.is_some(),
                item.was_tracked,
            );
            continue;
        }
        let shown = !item.pending_reveal;
        let blocked = item.surface_blocked || item.transitioning || !shown || !layer.interactive();
        let host_window = queries.hierarchy.get(entity);
        let header_frame = queries.header_frame(host_window);
        let visible_pane_count = queries.visible_pane_count(tab);
        let scale = vmux_flex::NodeRect::from(computed).scale();
        let Some((frame, logical)) =
            HiddenWebviewSizing::windowed_frame(computed).and_then(|pane_frame| {
                let frame =
                    WindowedFrameRect::for_page(pane_frame, header_frame, visible_pane_count);
                PaneFrame::from_windowed(frame, scale).map(|logical| (frame, logical))
            })
        else {
            applier.tracker.clear_frame(entity);
            applier.tracker.record_visibility(
                entity,
                shown,
                item.was_visible,
                item.raised.is_some(),
                item.was_tracked,
            );
            continue;
        };
        let url = item.page_meta.map(|meta| meta.url.as_str());
        let ring = rings.windowed_for(parent, pane_entity, visible_pane_count, url, scale);
        let window_capturing = host_window.is_some_and(|w| capturing.iter().any(|h| h.0 == w));
        applier.apply(
            entity,
            (frame, logical, scale),
            (header_frame.is_none(), visible_pane_count),
            ring,
            (window_capturing || item.transitioning, presentation),
            (item.raised, item.interactivity, item.was_visible),
            item.generation,
            (shown, blocked, force_raise),
            (
                item.ready,
                item.paint_ready,
                item.presentation_ready,
                item.hosted,
            ),
            host_window == focused_window.entity(),
            &mut visible_frames,
        );
        let was_raised =
            item.raised.is_some() || applier.tracker.browsers.windowed_view_ready(&entity);
        applier.tracker.record_visibility(
            entity,
            shown,
            item.was_visible,
            was_raised,
            item.was_tracked,
        );
    }
    if let Some(frames) = applier.frames.as_deref() {
        frames.0.set_frames(visible_frames);
    }
}

fn cleanup_untracked_windowed_frames(
    tracked_q: Query<Entity, With<WindowedFrameTracked>>,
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
