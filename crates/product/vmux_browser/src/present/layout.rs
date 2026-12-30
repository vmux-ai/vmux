use super::frame::{HiddenWebviewSizing, WindowedFrameRect};
use super::{KeyboardTargetSet, LayoutChildrenSet, LayoutKeyboardHost, NativeSyncSet};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use vmux_cef::prelude::*;
use vmux_contract::command_bar::PendingCommandBarReveal;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::stack::{FocusedStack, LayoutFocus};
use vmux_contract::layout::surface::{
    Browser, LayoutCef, SurfaceBlocked, SurfaceHandoff, SurfacePresentationReady,
};
use vmux_contract::layout::tab::{Layer as PresentationLayer, Tab};
use vmux_contract::layout::window::{FocusedWindow, VmuxWindow, WindowHierarchy};
use vmux_contract::layout::{
    Header, NativeSelectionCommitted, Open, PendingWebviewReveal, SideSheet, StackRect,
};
use vmux_contract::overlay::WindowOverlay;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{KeyboardOwner, PagePresented};
use vmux_flex::prelude::*;

pub(super) struct LayoutPresentationPlugin;

impl Plugin for LayoutPresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NativeSelectionCommitted>()
            .add_systems(PostUpdate, sync_keyboard_target.in_set(KeyboardTargetSet))
            .add_systems(PostUpdate, sync_children_to_ui.in_set(LayoutChildrenSet))
            .add_systems(
                PostUpdate,
                sync_keyboard_target
                    .in_set(NativeSyncSet::Keyboard)
                    .run_if(on_message::<NativeSelectionCommitted>),
            )
            .add_systems(
                PostUpdate,
                sync_children_to_ui
                    .in_set(NativeSyncSet::LayoutChildren)
                    .run_if(on_message::<NativeSelectionCommitted>),
            );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct WindowFrameQueries<'w, 's> {
    stack_rect: Query<'w, 's, &'static StackRect>,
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

    pub(super) fn windowed_frame(&self, rect: &ComputedNode) -> Option<WindowedFrameRect> {
        let node = vmux_flex::NodeRect::from(rect);
        if node.is_empty() {
            return None;
        }
        let min = node.min();
        Some(WindowedFrameRect {
            left: min.x,
            top: min.y,
            width: rect.size.x,
            height: rect.size.y,
        })
    }

    pub(super) fn header_frame(&self, host_window: Option<Entity>) -> Option<WindowedFrameRect> {
        let host_window = host_window?;
        self.header_rect.iter().find_map(|(header, rect)| {
            (self.hierarchy.get(header) == Some(host_window))
                .then(|| self.windowed_frame(rect))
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
    focus: FocusedStack,
    modal_q: Query<(Entity, &Node, Has<KeyboardOwner>, Option<&HostWindow>), With<WindowOverlay>>,
    layout_keyboard_q: Query<(Entity, &HostWindow), LayoutKeyboardHost>,
    focused_window: FocusedWindow,
    content_q: Populated<
        (
            Entity,
            Has<KeyboardOwner>,
            Has<SurfaceHandoff>,
            Has<SurfaceBlocked>,
            Has<Header>,
            Has<SideSheet>,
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
        for (browser_e, has_kb, _, _, _, _) in &content_q {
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
        for (browser_e, has_kb, _, _, _, _) in &content_q {
            if has_kb {
                commands.entity(browser_e).try_remove::<KeyboardOwner>();
            }
        }
        return;
    }

    let focused_target = focus.stack.and_then(|stack| {
        content_q
            .iter()
            .find(
                |(browser, _, handing_off, blocked, is_header, is_side_sheet)| {
                    !*handing_off
                        && !*blocked
                        && !*is_header
                        && !*is_side_sheet
                        && presentation
                            .child_of
                            .get(*browser)
                            .is_ok_and(|parent| parent.parent() == stack)
                        && presentation.presentation(*browser) == PresentationLayer::Current
                },
            )
            .map(|(browser, _, _, _, _, _)| browser)
    });
    let target = focused_target;

    for (browser, has_keyboard, _, _, is_header, is_side_sheet) in &content_q {
        if is_header || is_side_sheet {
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

struct ApplyChildTransform {
    browser: Entity,
    presented: bool,
    is_windowed: bool,
    should_present: bool,
    scale: Vec3,
    translation: Vec3,
    dip: Option<Vec2>,
}

impl Command for ApplyChildTransform {
    type Out = ();

    fn apply(self, world: &mut World) {
        let ready = world.get::<PageReady>(self.browser).is_some();
        let hosted = world.get::<HostsPage>(self.browser).is_some();
        let presentation_ready = world
            .get::<SurfacePresentationReady>(self.browser)
            .is_some();
        let Ok(mut entity) = world.get_entity_mut(self.browser) else {
            return;
        };
        if self.should_present {
            if !self.presented {
                entity.insert(PagePresented);
            }
            if ready && !hosted && !self.is_windowed && !presentation_ready {
                entity.insert(SurfacePresentationReady);
            }
        } else if self.presented {
            entity.remove::<PagePresented>();
        }
        if let Some(mut tf) = entity.get_mut::<Transform>() {
            if tf.scale != self.scale {
                tf.scale = self.scale;
            }
            if tf.translation != self.translation {
                tf.translation = self.translation;
            }
        }
        if let Some(dip) = self.dip
            && let Some(mut webview_size) = entity.get_mut::<WebviewSize>()
            && webview_size.0 != dip
        {
            webview_size.0 = dip;
        }
    }
}

impl<'a>
    From<(
        (Entity, bool, Entity, Entity),
        (ComputedNode, Vec2, &'a ComputedNode),
        (PresentationLayer, bool, bool, bool),
        (bool, bool, bool),
        Option<&'a HistorySwipeVisualOffset>,
        (bool, bool),
    )> for ApplyChildTransform
{
    fn from(
        (
            (browser, presented, parent, glass_entity),
            (glass_rect, glass_size_px, computed),
            (branch_presentation, under_inactive_tab, is_cef_ui, pending_reveal),
            (is_status, is_side_sheet, is_modal),
            history_swipe_visual,
            (is_layout_cef, is_windowed),
        ): (
            (Entity, bool, Entity, Entity),
            (ComputedNode, Vec2, &'a ComputedNode),
            (PresentationLayer, bool, bool, bool),
            (bool, bool, bool),
            Option<&'a HistorySwipeVisualOffset>,
            (bool, bool),
        ),
    ) -> Self {
        let size_px = computed.size;
        let is_active_stack = matches!(
            branch_presentation,
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        let is_inactive_stack = parent != glass_entity
            && !is_cef_ui
            && branch_presentation == PresentationLayer::Hidden;
        let should_present = !pending_reveal && !is_inactive_stack && !under_inactive_tab;
        let scale = if pending_reveal || is_inactive_stack || under_inactive_tab {
            Vec3::splat(1e-6)
        } else {
            Vec3::new(
                size_px.x / glass_size_px.x,
                size_px.y / glass_size_px.y,
                1.0,
            )
        };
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
        let dip = (!(is_modal && is_windowed))
            .then(|| (size_px * computed.inverse_scale_factor).max(Vec2::splat(1.0)));
        Self {
            browser,
            presented,
            is_windowed,
            should_present,
            scale,
            translation,
            dip,
        }
    }
}

fn sync_children_to_ui(
    mut browser_q: Populated<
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
    queries: WindowFrameQueries,
    roots: Query<(Entity, &HostWindow, &ComputedNode), With<VmuxWindow>>,
    mut commands: Commands,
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
                    (entity, *node, vmux_flex::NodeRect::from(node).padding_box())
                })
        });
        let Some((glass_entity, glass_rect, glass_size_px)) =
            glass.filter(|(_, _, size)| size.x > 0.0 && size.y > 0.0)
        else {
            if presented {
                commands.entity(browser).remove::<PagePresented>();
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
        let renderable = (pending_reveal || !matches!(visibility, Some(Visibility::Hidden)))
            && computed.size.x > 0.0
            && computed.size.y > 0.0;
        let sizing = HiddenWebviewSizing::from((renderable, under_inactive_tab));
        if sizing != HiddenWebviewSizing::Render {
            let hidden = Vec3::splat(1.0e-6);
            if tf.scale != hidden {
                tf.scale = hidden;
            }
            if sizing == HiddenWebviewSizing::Collapse && webview_size.0 != Vec2::ONE {
                webview_size.0 = Vec2::ONE;
            }
            if presented {
                commands.entity(browser).remove::<PagePresented>();
            }
            continue;
        }
        commands.queue(ApplyChildTransform::from((
            (browser, presented, parent, glass_entity),
            (glass_rect, glass_size_px, computed),
            (
                branch_presentation,
                under_inactive_tab,
                is_cef_ui,
                pending_reveal,
            ),
            (status.is_some(), side_sheet.is_some(), modal.is_some()),
            history_swipe_visual,
            (is_layout_cef, is_windowed),
        )));
    }
}
