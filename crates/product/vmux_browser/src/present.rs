use crate::host::LayoutPointerCapture;
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use command_bar::CommandBarPresentationPlugin;
pub(crate) use command_bar::CommandBarWindowedFrame;
pub(crate) use frame::{AllCorners, FocusRing, PaneFrame, WindowedFrameRect};
use frame::{
    HiddenWebviewSizing, RaisedWindowedFrame, RecordWindowedVisibility, SyncWindowedInteractivity,
    WindowedFrameTracked, WindowedFrameVisible, WindowedInteractivity,
};
use layout::LayoutPresentationPlugin;
pub(crate) use layout::WindowFrameQueries;
use vmux_cef::prelude::{
    BinIpcSurfaceGeneration, Browsers, HostWindow, WebviewSource, WebviewWindowed, set_agent_badge,
    set_osr_hidden, set_osr_not_hidden, set_windowed_corner_cover, set_windowed_corner_radius,
    set_windowed_focus_ring, set_windowed_frame, set_windowed_z_position,
};
use vmux_contract::bookmark::{BookmarkContextMenuActive, BookmarkTextInputActive};
use vmux_contract::command_bar::CommandBarPanelActive;
use vmux_contract::overlay::WindowOverlay;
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
        app.add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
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

impl From<(&WindowedBrowserItem<'_, '_>, bool)> for SyncWindowedInteractivity {
    fn from((item, interactive): (&WindowedBrowserItem<'_, '_>, bool)) -> Self {
        Self {
            entity: item.entity,
            current: item.interactivity.copied(),
            generation: item.generation.map_or(0, |generation| generation.0),
            interactive,
        }
    }
}

impl From<(&WindowedBrowserItem<'_, '_>, bool, bool, bool)> for RecordWindowedVisibility {
    fn from(
        (item, shown, was_raised, clear_frame): (&WindowedBrowserItem<'_, '_>, bool, bool, bool),
    ) -> Self {
        Self {
            entity: item.entity,
            shown,
            was_visible: item.was_visible,
            was_raised,
            was_tracked: item.was_tracked,
            clear_frame,
        }
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct VisibleWindowedFrameApplier<'w, 's> {
    browsers: NonSend<'w, Browsers>,
    commands: Commands<'w, 's>,
    settings: Query<'w, 's, &'static LayoutSettings>,
    clear_colors: Query<'w, 's, &'static vmux_layout::window::WindowBackground>,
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
        let reveal = WindowedFrameRect::needs_reveal(became_visible, browser_ready, was_raised);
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
        let all_corners = WindowedFrameRect::all_corners(layout_hidden, visible_pane_count);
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
        let c = bg.0.to_srgba();
        set_windowed_corner_cover(
            &self.browsers,
            &entity,
            radius,
            scale,
            all_corners,
            [c.red, c.green, c.blue],
        );
        if browser_ready {
            if shown && item.ready && !item.paint_ready {
                cmds.insert(vmux_layout::hosted_page::SurfacePaintReady);
            }
            if shown && item.ready && !item.presentation_ready {
                cmds.insert(vmux_layout::hosted_page::SurfacePresentationReady);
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
    focus: vmux_layout::stack::FocusedStack,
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
        frames.0.set_frames(visible_frames);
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

#[cfg(test)]
mod tests;
