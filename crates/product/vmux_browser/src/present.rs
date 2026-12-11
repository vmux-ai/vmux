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

#[derive(bevy::ecs::system::SystemParam)]
struct VisibleWindowedFrameApplier<'w, 's> {
    browsers: NonSend<'w, Browsers>,
    settings: Res<'w, AppSettings>,
    clear_color: Res<'w, vmux_layout::window::WindowBackground>,
    memory: ResMut<'w, FrameSyncMemory>,
    commands: Commands<'w, 's>,
}

impl VisibleWindowedFrameApplier<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &mut self,
        (entity, parent): (Entity, Entity),
        (frame, logical, scale): (WindowedFrameRect, PaneFrame, f32),
        (layout_hidden, visible_pane_count): (bool, usize),
        (focus, agent, page_url): (&ActiveStack, Option<(&str, ActiveStack)>, Option<&str>),
        (capture_or_transition, presentation): (bool, PresentationLayer),
        generation: Option<&BinIpcSurfaceGeneration>,
        (shown, blocked, force_raise): (bool, bool, bool),
        (ready, paint_ready, presentation_ready, hosted): (bool, bool, bool, bool),
        in_focused_window: bool,
    ) {
        let became_visible = !self.memory.visible_pages.contains(&entity);
        let browser_ready = self.browsers.windowed_view_ready(&entity);
        let was_raised = self.memory.raised_frame.contains_key(&entity);
        let first_native_frame = browser_ready && !was_raised;
        let reveal = WindowedFrameRect::needs_reveal(became_visible, browser_ready, was_raised);
        let key = (
            frame.left.round() as i32,
            frame.top.round() as i32,
            frame.width.round() as i32,
            frame.height.round() as i32,
            scale.to_bits(),
        );
        let (b, m) = (&self.browsers, &mut self.memory);
        if !browser_ready || m.raised_frame.get(&entity) != Some(&key) {
            b.set_windowed_frame(
                &entity,
                frame.left,
                frame.top,
                frame.width,
                frame.height,
                scale,
            );
        }
        if reveal && shown {
            b.set_windowed_hidden(&entity, false);
        }
        frame::FrameSyncMemoryMut(m).sync_interactivity(b, entity, generation, !blocked);
        b.set_windowed_z_position(
            &entity,
            WindowedFrameRect::z_position(capture_or_transition, presentation),
        );
        let all_corners = WindowedFrameRect::all_corners(layout_hidden, visible_pane_count);
        let radius = self.settings.layout.radius * scale;
        b.set_windowed_corner_radius(&entity, radius, scale, all_corners);
        let (focus_ring_width, focus_ring_rgb) = frame::FocusRingOps::windowed_for(
            parent,
            focus,
            visible_pane_count,
            agent,
            page_url,
            &self.settings,
            scale,
        );
        b.set_windowed_focus_ring(&entity, focus_ring_width, scale, focus_ring_rgb);
        self.commands.entity(entity).insert((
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
                self.commands
                    .entity(entity)
                    .insert(vmux_layout::hosted_page::SurfacePaintReady);
            }
            if shown && ready && !presentation_ready {
                self.commands
                    .entity(entity)
                    .insert(vmux_layout::hosted_page::SurfacePresentationReady);
            }
            m.raised_frame.insert(entity, key);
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
            m.visible_frames.push(frame);
        }
    }
}

type WindowedBrowserQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ComputedNode,
        &'static ChildOf,
        Option<&'static Visibility>,
        Has<PendingWebviewReveal>,
        Has<vmux_layout::hosted_page::SurfaceBlocked>,
        Has<vmux_ecs::PageTransition>,
        Has<PageReady>,
        Has<vmux_layout::hosted_page::SurfacePaintReady>,
        Has<vmux_layout::hosted_page::SurfacePresentationReady>,
        Has<crate::HostedPageLifecycle>,
        Option<&'static BinIpcSurfaceGeneration>,
        Option<&'static vmux_ecs::PageMetadata>,
    ),
    (
        With<Browser>,
        With<WebviewWindowed>,
        Without<LayoutCef>,
        Without<WindowOverlay>,
    ),
>;

fn sync_windowed_frames(
    mut applier: VisibleWindowedFrameApplier,
    added_hidden_windows: Query<(), Added<vmux_layout::toggle::LayoutHidden>>,
    mut removed_hidden_windows: RemovedComponents<vmux_layout::toggle::LayoutHidden>,
    focus: vmux_layout::stack::FocusedStack,
    active_panes: vmux_layout::active_pane::ActivePaneQuery,
    browser_q: WindowedBrowserQuery,
    queries: WindowFrameQueries,
    focused_window: vmux_layout::window::FocusedWindow,
    capturing: Query<(), (With<LayoutCef>, LayoutPointerCapture)>,
) {
    let force_raise = !added_hidden_windows.is_empty() || removed_hidden_windows.read().count() > 0;
    let (mut hidden, mut visible) = (Vec::new(), Vec::new());
    applier.memory.visible_frames.clear();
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
        page_meta,
    ) in &browser_q
    {
        let parent = child_of.get();
        let (pane_entity, computed) = queries.pane_and_computed(parent, self_computed);
        let (tab, presentation) = (queries.tab_ancestor(parent), queries.presentation(parent));
        let stack_active = matches!(
            presentation,
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        let renderable = HiddenWebviewSizing::is_renderable(
            computed.size,
            visibility,
            pending_reveal || transitioning,
        );
        let layer = vmux_layout::presentation::LayerOps(presentation);
        if !WindowedFrameRect::is_visible(
            renderable,
            layer.visible(),
            stack_active,
            presentation == PresentationLayer::Retained,
        ) {
            frame::FrameSyncMemoryMut(&mut applier.memory).sync_interactivity(
                &applier.browsers,
                entity,
                generation,
                false,
            );
            applier
                .commands
                .entity(entity)
                .remove::<(PaneFrame, FocusRing, AllCorners)>();
            hidden.push(entity);
            continue;
        }
        let shown = !pending_reveal;
        let blocked = surface_blocked || transitioning || !shown || !layer.interactive();
        if shown {
            visible.push(entity);
        } else {
            hidden.push(entity);
        }
        let host_window = queries.hierarchy.get(entity);
        let header_frame = queries.header_frame(host_window);
        let visible_pane_count = queries.visible_pane_count(tab);
        let scale = vmux_flex::ComputedNodeOps(computed).scale();
        let Some((frame, logical)) =
            WindowedFrameRect::from_node(computed).and_then(|pane_frame| {
                let frame =
                    WindowedFrameRect::for_page(pane_frame, header_frame, visible_pane_count);
                PaneFrame::from_windowed(frame, scale).map(|logical| (frame, logical))
            })
        else {
            applier
                .commands
                .entity(entity)
                .remove::<(PaneFrame, FocusRing, AllCorners)>();
            continue;
        };
        applier.apply(
            (entity, parent),
            (frame, logical, scale),
            (header_frame.is_none(), visible_pane_count),
            (
                &focus,
                active_panes.agent_in_pane(pane_entity),
                page_meta.map(|meta| meta.url.as_str()),
            ),
            (!capturing.is_empty() || transitioning, presentation),
            generation,
            (shown, blocked, force_raise),
            (ready, paint_ready, presentation_ready, hosted),
            host_window == focused_window.entity(),
        );
    }
    let removed = frame::FrameSyncMemoryMut(&mut applier.memory).finalize_windowed_pass(
        &applier.browsers,
        visible,
        hidden,
    );
    for entity in removed {
        applier
            .commands
            .entity(entity)
            .try_remove::<(PaneFrame, FocusRing, AllCorners)>();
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
