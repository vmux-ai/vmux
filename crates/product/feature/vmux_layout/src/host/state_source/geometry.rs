use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::{UiStateFlushSet, UiStateWrite};
use vmux_flex::prelude::*;

use crate::event::{ClampedSideSheetWidth, HEADER_HEIGHT_PX, LayoutGeometry, SIDE_SHEET_GAP_PX};
use crate::settings::LayoutSettings;
use crate::side_sheet::{SideSheet, SideSheetPosition};
use crate::state::LayoutUiState;
use crate::toggle::{LayoutHidden, UrlBarHidden};
use crate::window::VmuxWindow;
use crate::zen_peek::ZenPeek;
use crate::{Header, Open};

use super::{LayoutGeometryRevision, LayoutProjection, LayoutStateSourceSet};

pub(super) struct GeometryPlugin;

impl Plugin for GeometryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (mark_computed, push)
                .chain()
                .before(UiStateFlushSet)
                .after(LayoutSystems::Layout)
                .after(LayoutStateSourceSet::MarkDirty),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutWindowPadding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl LayoutWindowPadding {
    pub fn from_node(node: &Node) -> Self {
        Self {
            top: Self::px(node.padding.top),
            right: Self::px(node.padding.right),
            bottom: Self::px(node.padding.bottom),
            left: Self::px(node.padding.left),
        }
    }

    pub fn from_settings(settings: &LayoutSettings) -> Self {
        let padding = settings.window.padding;
        Self {
            top: padding,
            right: padding,
            bottom: padding,
            left: padding,
        }
    }

    fn px(value: Val) -> f32 {
        match value {
            Val::Px(px) => px,
            _ => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutFixedOffsets {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub height: f32,
}

impl LayoutFixedOffsets {
    pub fn from_node(rect: &ComputedNode, window_width_px: f32) -> Option<Self> {
        if NodeRect::from(rect).is_empty() || window_width_px <= 0.0 {
            return None;
        }
        let logical = NodeRect::from(LogicalComputedNode::from(rect).0);
        let window_width = window_width_px * rect.inverse_scale_factor.max(1.0e-6);
        Some(Self {
            left: logical.min().x,
            top: logical.min().y,
            right: window_width - logical.max().x,
            height: logical.size.y,
        })
    }
}

fn mark_computed(
    _headers: Populated<(), (With<Header>, Changed<ComputedNode>)>,
    mut geometry_revision: Single<&mut LayoutGeometryRevision>,
) {
    geometry_revision.0 = geometry_revision.0.wrapping_add(1);
}

fn push(
    mut projection: LayoutProjection<LayoutGeometry>,
    geometry_revision: Single<&LayoutGeometryRevision>,
    header_q: Query<(Entity, Has<Open>, Option<&ComputedNode>), With<Header>>,
    side_sheet_q: Query<(Entity, &SideSheetPosition, Has<Open>, &Node), With<SideSheet>>,
    window_q: Query<(&HostWindow, &Node), With<VmuxWindow>>,
    windows: Query<(
        &Window,
        Has<LayoutHidden>,
        Has<UrlBarHidden>,
        Option<&ZenPeek>,
    )>,
    settings: Query<&LayoutSettings>,
    mut annotation_insets: Query<
        &mut vmux_contract::overlay::AnnotationViewportInset,
        Without<Window>,
    >,
) {
    let Some(target) = projection.target_for_revision(geometry_revision.0, false) else {
        return;
    };
    let cef_e = target.entity;
    let Some(host_window) = projection.layout.hierarchy.get(cef_e) else {
        return;
    };
    let default_settings = LayoutSettings::default();
    let settings = settings.iter().next().unwrap_or(&default_settings);
    let window_padding = window_q
        .iter()
        .find_map(|(host, node)| (host.0 == host_window).then_some(node))
        .map(LayoutWindowPadding::from_node)
        .unwrap_or_else(|| LayoutWindowPadding::from_settings(settings));
    let header_open = header_q.iter().any(|(entity, is_open, _)| {
        is_open && projection.layout.hierarchy.get(entity) == Some(host_window)
    });
    let (window_width_px, zen, url_bar_hidden, peek) = windows
        .get(host_window)
        .ok()
        .map(|(window, zen, url, peek)| {
            (
                window.resolution.physical_width() as f32,
                zen,
                url,
                peek.copied().unwrap_or_default(),
            )
        })
        .unwrap_or((0.0, false, false, ZenPeek::default()));
    let header_offsets = header_q.iter().find_map(|(entity, _, computed)| {
        if projection.layout.hierarchy.get(entity) == Some(host_window) {
            LayoutFixedOffsets::from_node(computed?, window_width_px)
        } else {
            None
        }
    });
    let mut side_sheet_open = false;
    let mut side_sheet_width = ClampedSideSheetWidth::from(settings.side_sheet.width).0;
    for (entity, position, is_open, node) in &side_sheet_q {
        if *position != SideSheetPosition::Left
            || projection.layout.hierarchy.get(entity) != Some(host_window)
        {
            continue;
        }
        side_sheet_open = is_open;
        if let Val::Px(width) = node.width {
            side_sheet_width = width;
        }
        break;
    }
    let pane_gap = window_q
        .iter()
        .find(|(host, _)| host.0 == host_window)
        .and_then(|(_, node)| match node.column_gap {
            Val::Px(gap) => Some(gap),
            _ => None,
        })
        .unwrap_or(SIDE_SHEET_GAP_PX);
    let payload = LayoutGeometry {
        zen,
        url_bar_hidden,
        header_open,
        side_sheet_open,
        header_peek: zen && peek.header,
        side_sheet_peek: zen && peek.side_sheet,
        header_height: header_offsets
            .map(|offsets| offsets.height)
            .unwrap_or(HEADER_HEIGHT_PX),
        side_sheet_width,
        side_sheet_content_width: ClampedSideSheetWidth::from(settings.side_sheet.width).0,
        pane_gap,
        radius: settings.radius,
        header_left: header_offsets.map(|offsets| offsets.left),
        header_top: header_offsets.map(|offsets| offsets.top),
        header_right: header_offsets.map(|offsets| offsets.right),
        window_pad_top: window_padding.top,
        window_pad_right: window_padding.right,
        window_pad_bottom: window_padding.bottom,
        window_pad_left: window_padding.left,
    };
    let is_focused = windows
        .get(host_window)
        .is_ok_and(|(w, ..)| w.focused || windows.iter().count() == 1);
    let mut annotation_inset = annotation_insets.iter_mut().next();
    AnnotationInsetSync(&payload).apply(annotation_inset.as_deref_mut(), is_focused);
    let body = ron::ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(cef_e, &payload));
}

struct AnnotationInsetSync<'a>(&'a LayoutGeometry);

impl AnnotationInsetSync<'_> {
    fn apply(
        self,
        inset: Option<&mut vmux_contract::overlay::AnnotationViewportInset>,
        active: bool,
    ) {
        let Some(inset) = inset.filter(|_| active) else {
            return;
        };
        let top_px = if self.0.header_open {
            self.0.header_top() + self.0.header_height
        } else {
            self.0.window_pad_top
        };
        *inset = vmux_contract::overlay::AnnotationViewportInset {
            left_px: self.0.main_cef_left(),
            top_px,
            right_px: self.0.window_pad_right,
            bottom_px: self.0.window_pad_bottom,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_math::prelude::*;

    #[test]
    fn computed_header_resize_invalidates_layout_geometry() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_systems(Update, mark_computed);
        app.world_mut().spawn(LayoutGeometryRevision::default());
        let header = app
            .world_mut()
            .spawn((Header, ComputedNode::default()))
            .id();

        app.update();
        let added = app
            .world_mut()
            .query::<&LayoutGeometryRevision>()
            .single(app.world())
            .unwrap()
            .0;
        app.update();
        let stable = app
            .world_mut()
            .query::<&LayoutGeometryRevision>()
            .single(app.world())
            .unwrap()
            .0;
        assert_eq!(stable, added);

        app.world_mut()
            .get_mut::<ComputedNode>(header)
            .unwrap()
            .size = Vec2::new(800.0, 84.0);
        app.update();

        let resized = app
            .world_mut()
            .query::<&LayoutGeometryRevision>()
            .single(app.world())
            .unwrap()
            .0;
        assert!(resized > stable);
    }
}
