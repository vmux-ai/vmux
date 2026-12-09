use super::frame::{HiddenWebviewSizing, WindowedFrameRect};
use super::{KeyboardTargetSet, LayoutChildrenSet, LayoutKeyboardHost, NativeSyncSet};
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use bevy_cef::prelude::*;
use vmux_command::PendingCommandBarReveal;
use vmux_ecs::overlay::WindowOverlay;
use vmux_ecs::page::PageReady;
use vmux_ecs::{KeyboardOwner, PagePresented};
use vmux_flex::prelude::*;
use vmux_layout::{
    Browser, Header, LayoutCef, Open, PendingWebviewReveal,
    pane::Pane,
    presentation::Layer as PresentationLayer,
    side_sheet::SideSheet,
    stack::LayoutFocus,
    tab::Tab,
    window::{VmuxWindow, WindowHierarchy},
};

pub(super) struct LayoutPresentationPlugin;

impl Plugin for LayoutPresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
            .add_systems(PostUpdate, sync_keyboard_target.in_set(KeyboardTargetSet))
            .add_systems(PostUpdate, sync_children_to_ui.in_set(LayoutChildrenSet))
            .add_systems(
                PostUpdate,
                sync_keyboard_target
                    .in_set(NativeSyncSet::Keyboard)
                    .run_if(on_message::<vmux_layout::presentation::NativeSelectionCommitted>),
            )
            .add_systems(
                PostUpdate,
                sync_children_to_ui
                    .in_set(NativeSyncSet::LayoutChildren)
                    .run_if(on_message::<vmux_layout::presentation::NativeSelectionCommitted>),
            );
    }
}

#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct WindowFrameQueries<'w, 's> {
    stack_rect: Query<'w, 's, &'static vmux_layout::presentation::StackRect>,
    pub(super) hierarchy: WindowHierarchy<'w, 's>,
    pub(super) child_of: Query<'w, 's, &'static ChildOf>,
    focus: LayoutFocus<'w, 's>,
    pane_rect: Query<'w, 's, &'static ComputedNode, With<Pane>>,
    header_rect: Query<'w, 's, (Entity, &'static ComputedNode), (With<Header>, With<Open>)>,
    tabs: Query<'w, 's, (), With<Tab>>,
    layers: Query<'w, 's, &'static PresentationLayer>,
}

impl WindowFrameQueries<'_, '_> {
    pub(crate) fn tab_ancestor(&self, start: Entity) -> Option<Entity> {
        let mut entity = start;
        loop {
            if self.tabs.contains(entity) {
                return Some(entity);
            }
            entity = self.child_of.get(entity).ok()?.get();
        }
    }

    pub(crate) fn presentation(&self, start: Entity) -> PresentationLayer {
        let mut entity = start;
        let mut resolved = PresentationLayer::Current;
        for _ in 0..32 {
            if let Ok(layer) = self.layers.get(entity) {
                match *layer {
                    PresentationLayer::Hidden => return PresentationLayer::Hidden,
                    PresentationLayer::Retained => resolved = PresentationLayer::Retained,
                    PresentationLayer::Incoming if resolved != PresentationLayer::Retained => {
                        resolved = PresentationLayer::Incoming;
                    }
                    PresentationLayer::Current | PresentationLayer::Incoming => {}
                }
            }
            let Ok(parent) = self.child_of.get(entity) else {
                break;
            };
            entity = parent.parent();
        }
        resolved
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn page_is_active(&self, page: Entity) -> bool {
        matches!(
            self.presentation(page),
            PresentationLayer::Current | PresentationLayer::Incoming
        )
    }

    pub(super) fn pane_and_computed<'a>(
        &'a self,
        parent: Entity,
        fallback: &'a ComputedNode,
    ) -> (Entity, &'a ComputedNode) {
        let pane_entity = self
            .child_of
            .get(parent)
            .map(|co| co.get())
            .unwrap_or(parent);
        let computed = self.pane_rect.get(pane_entity).unwrap_or(fallback);
        let computed = self
            .stack_rect
            .get(parent)
            .map(|rect| &rect.0)
            .unwrap_or(computed);
        (pane_entity, computed)
    }

    pub(super) fn header_frame(&self, host_window: Option<Entity>) -> Option<WindowedFrameRect> {
        let host_window = host_window?;
        self.header_rect.iter().find_map(|(header, rect)| {
            (self.hierarchy.get(header) == Some(host_window))
                .then(|| WindowedFrameRect::from_node(rect))
                .flatten()
        })
    }

    pub(super) fn visible_pane_count(&self, tab: Option<Entity>) -> usize {
        tab.map(|tab| self.focus.leaves(tab).len())
            .filter(|count| *count > 0)
            .unwrap_or_else(|| self.focus.leaf_count().max(1))
    }
}

fn sync_keyboard_target(
    presentation: WindowFrameQueries,
    focus: vmux_layout::stack::FocusedStack,
    status_q: Query<(), With<Header>>,
    side_sheet_q: Query<(), With<SideSheet>>,
    modal_q: Query<(Entity, &Node, Has<KeyboardOwner>, Option<&HostWindow>), With<WindowOverlay>>,
    layout_keyboard_q: Query<(Entity, &HostWindow), LayoutKeyboardHost>,
    focused_window: vmux_layout::window::FocusedWindow,
    content_q: Query<
        (
            Entity,
            Has<KeyboardOwner>,
            Has<vmux_layout::hosted_page::SurfaceHandoff>,
            Has<vmux_layout::hosted_page::SurfaceBlocked>,
        ),
        With<Browser>,
    >,
    mut commands: Commands,
) {
    if let Some(modal) = modal_q
        .iter()
        .find_map(|(entity, node, keyboard_target, host)| {
            (node.display != Display::None
                && keyboard_target
                && host.is_none_or(|host| Some(host.0) == focused_window.entity()))
            .then_some(entity)
        })
    {
        for (browser_e, has_kb, _, _) in &content_q {
            if browser_e != modal && has_kb {
                commands.entity(browser_e).try_remove::<KeyboardOwner>();
            }
        }
        return;
    }

    if layout_keyboard_q
        .iter()
        .any(|(_, host)| Some(host.0) == focused_window.entity())
    {
        for (browser_e, has_kb, _, _) in &content_q {
            if has_kb {
                commands.entity(browser_e).try_remove::<KeyboardOwner>();
            }
        }
        return;
    }

    let focused_target = focus.stack.and_then(|stack| {
        content_q
            .iter()
            .find(|(browser, _, handing_off, blocked)| {
                !*handing_off
                    && !*blocked
                    && !status_q.contains(*browser)
                    && !side_sheet_q.contains(*browser)
                    && presentation
                        .child_of
                        .get(*browser)
                        .is_ok_and(|parent| parent.parent() == stack)
                    && vmux_layout::presentation::LayerOps(presentation.presentation(*browser))
                        .interactive()
            })
            .map(|(browser, _, _, _)| browser)
    });
    let target = focused_target;

    for (browser, has_keyboard, _, _) in &content_q {
        if status_q.contains(browser) || side_sheet_q.contains(browser) {
            continue;
        }
        if target == Some(browser) {
            if !has_keyboard {
                commands.entity(browser).try_insert(KeyboardOwner);
            }
        } else if has_keyboard {
            commands.entity(browser).try_remove::<KeyboardOwner>();
        }
    }
}

fn sync_children_to_ui(
    mut browser_q: Query<
        (
            Entity,
            &mut Transform,
            &ComputedNode,
            &ChildOf,
            &mut WebviewSize,
            Option<&Header>,
            Option<&SideSheet>,
            Option<&WindowOverlay>,
            Option<&Visibility>,
            Option<&HistorySwipeVisualOffset>,
            Has<PendingWebviewReveal>,
            Has<PendingCommandBarReveal>,
            Has<LayoutCef>,
            Has<WebviewWindowed>,
            Has<PagePresented>,
        ),
        With<Browser>,
    >,
    readiness: Query<
        (
            Has<PageReady>,
            Has<vmux_ecs::page::HostsPage>,
            Has<vmux_layout::hosted_page::SurfacePresentationReady>,
        ),
        With<Browser>,
    >,
    queries: WindowFrameQueries,
    roots: Query<(Entity, &HostWindow, &ComputedNode), With<VmuxWindow>>,
    mut child_sync: ChildTransformSync,
) {
    for (
        browser,
        mut tf,
        self_computed,
        child_of,
        mut webview_size,
        status,
        side_sheet,
        modal,
        visibility,
        history_swipe_visual,
        pending_webview_reveal,
        pending_command_bar_reveal,
        is_layout_cef,
        is_windowed,
        presented,
    ) in browser_q.iter_mut()
    {
        let glass = queries.hierarchy.get(browser).and_then(|host_window| {
            roots
                .iter()
                .find(|(_, host, _)| host.0 == host_window)
                .map(|(entity, _, node)| {
                    (
                        entity,
                        *node,
                        vmux_flex::ComputedNodeOps(node).padding_box(),
                    )
                })
        });
        let Some((glass_entity, glass_rect, glass_size_px)) =
            glass.filter(|(_, _, size)| size.x > 0.0 && size.y > 0.0)
        else {
            if presented {
                child_sync
                    .commands
                    .entity(browser)
                    .remove::<PagePresented>();
            }
            continue;
        };
        let parent = child_of.get();
        let (_, computed) = queries.pane_and_computed(parent, self_computed);
        let is_cef_ui = status.is_some() || side_sheet.is_some() || modal.is_some();
        let branch_presentation = queries.presentation(parent);
        let under_inactive_tab = parent != glass_entity
            && !is_cef_ui
            && branch_presentation == PresentationLayer::Hidden;
        let pending_reveal = pending_webview_reveal || pending_command_bar_reveal;
        let renderable =
            HiddenWebviewSizing::is_renderable(computed.size, visibility, pending_reveal);
        let sizing =
            super::frame::FrameSyncMemoryOps::hidden_webview_sizing(renderable, under_inactive_tab);
        if sizing != HiddenWebviewSizing::Render {
            let hidden = Vec3::splat(1.0e-6);
            if tf.scale != hidden {
                tf.scale = hidden;
            }
            if sizing == HiddenWebviewSizing::Collapse && webview_size.0 != Vec2::ONE {
                webview_size.0 = Vec2::ONE;
            }
            if presented {
                child_sync
                    .commands
                    .entity(browser)
                    .remove::<PagePresented>();
            }
            continue;
        }
        let readiness = readiness.get(browser).unwrap_or((false, false, false));
        child_sync.sync(
            browser,
            parent,
            glass_entity,
            glass_rect,
            glass_size_px,
            computed,
            &mut tf,
            &mut webview_size,
            branch_presentation,
            under_inactive_tab,
            is_cef_ui,
            (status.is_some(), side_sheet.is_some(), modal.is_some()),
            history_swipe_visual,
            pending_reveal,
            (is_layout_cef, is_windowed, presented),
            readiness,
        );
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct ChildTransformSync<'w, 's> {
    commands: Commands<'w, 's>,
}

impl ChildTransformSync<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        browser: Entity,
        parent: Entity,
        glass_entity: Entity,
        glass_rect: ComputedNode,
        glass_size_px: Vec2,
        computed: &ComputedNode,
        tf: &mut Transform,
        webview_size: &mut WebviewSize,
        branch_presentation: PresentationLayer,
        under_inactive_tab: bool,
        is_cef_ui: bool,
        surface_roles: (bool, bool, bool),
        history_swipe_visual: Option<&HistorySwipeVisualOffset>,
        pending_reveal: bool,
        flags: (bool, bool, bool),
        readiness: (bool, bool, bool),
    ) {
        let (is_status, is_side_sheet, is_modal) = surface_roles;
        let (is_layout_cef, is_windowed, presented) = flags;
        let (ready, hosted, presentation_ready) = readiness;
        let size_px = computed.size;
        let is_active_stack = matches!(
            branch_presentation,
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        let is_inactive_stack = parent != glass_entity
            && !is_cef_ui
            && branch_presentation == PresentationLayer::Hidden;
        let is_inactive_tab = under_inactive_tab;
        let should_present = !pending_reveal && !is_inactive_stack && !is_inactive_tab;
        if should_present {
            if !presented {
                self.commands.entity(browser).insert(PagePresented);
            }
            if ready && !hosted && !is_windowed && !presentation_ready {
                self.commands
                    .entity(browser)
                    .insert(vmux_layout::hosted_page::SurfacePresentationReady);
            }
        } else if presented {
            self.commands.entity(browser).remove::<PagePresented>();
        }
        let sx = size_px.x / glass_size_px.x;
        let sy = size_px.y / glass_size_px.y;
        let new_scale = if pending_reveal || is_inactive_stack || is_inactive_tab {
            Vec3::splat(1e-6)
        } else {
            Vec3::new(sx, sy, 1.0)
        };
        if tf.scale != new_scale {
            tf.scale = new_scale;
        }
        let delta_px = computed.center - glass_rect.center;
        let tx = delta_px.x / glass_size_px.x;
        let ty = -delta_px.y / glass_size_px.y;
        let z = if is_modal {
            VmuxWindow::WEBVIEW_Z_MODAL
        } else if is_layout_cef || is_status {
            VmuxWindow::WEBVIEW_Z_HEADER
        } else if is_side_sheet {
            VmuxWindow::WEBVIEW_Z_SIDE_SHEET
        } else if parent != glass_entity {
            if is_active_stack {
                VmuxWindow::WEBVIEW_Z_MAIN
            } else {
                VmuxWindow::WEBVIEW_Z_MAIN - 0.01
            }
        } else {
            VmuxWindow::WEBVIEW_Z_BASE
        };
        let history_swipe_tx = if parent != glass_entity && !is_cef_ui {
            history_swipe_visual
                .map(|visual| visual.offset_px / glass_size_px.x)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let translation = Vec3::new(tx + history_swipe_tx, ty, z);
        if tf.translation != translation {
            tf.translation = translation;
        }
        if is_modal && is_windowed {
            return;
        }
        let dip = (size_px * computed.inverse_scale_factor).max(Vec2::splat(1.0));
        if webview_size.0 != dip {
            webview_size.0 = dip;
        }
    }
}
