use bevy::prelude::Entity;

use crate::world::{Divider, LayoutProjection, Rect, SplitAxis};

impl LayoutProjection<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn layout_split_children(
        &self,
        split: Entity,
        children: &[Entity],
        axis: SplitAxis,
        area: Rect,
        pane_gap: bool,
        rects: &mut Vec<(Entity, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        let weights: Vec<f32> = children
            .iter()
            .map(|&child| {
                self.panes
                    .get(child)
                    .ok()
                    .and_then(|(_, node, _)| node.map(|n| n.flex_grow.max(0.05)))
                    .unwrap_or(1.0)
            })
            .collect();
        let total_weight: f32 = weights.iter().sum::<f32>().max(0.05);
        let sep = u16::from(!pane_gap);
        let sep_count = children.len().saturating_sub(1) as u16;
        let (total_span, min_span) = match axis {
            SplitAxis::Vertical => (area.w, 2u16),
            SplitAxis::Horizontal => (area.h, 1u16),
        };
        let avail = total_span.saturating_sub(sep * sep_count);
        let mut remaining = avail;
        let mut spans = Vec::with_capacity(children.len());
        for (index, &weight) in weights.iter().enumerate() {
            let is_last = index + 1 == children.len();
            let rest = (children.len() - index - 1) as u16;
            let proportional = (f32::from(avail) * (weight / total_weight)).round() as u16;
            let span = if is_last {
                remaining.max(1)
            } else if remaining >= min_span.saturating_mul(rest.saturating_add(1)) {
                let max_span = remaining.saturating_sub(min_span.saturating_mul(rest));
                proportional.clamp(min_span, max_span)
            } else {
                let max_span = remaining.saturating_sub(rest).max(1);
                proportional.clamp(1, max_span)
            };
            spans.push(span);
            remaining = remaining.saturating_sub(span);
        }
        let mut cursor = match axis {
            SplitAxis::Vertical => area.x,
            SplitAxis::Horizontal => area.y,
        };
        for (index, (&child, &span)) in children.iter().zip(&spans).enumerate() {
            let child_rect = match axis {
                SplitAxis::Vertical => Rect {
                    x: cursor,
                    y: area.y,
                    w: span,
                    h: area.h,
                },
                SplitAxis::Horizontal => Rect {
                    x: area.x,
                    y: cursor,
                    w: area.w,
                    h: span,
                },
            };
            self.layout_pane_subtree(child, child_rect, pane_gap, rects, dividers);
            cursor = cursor.saturating_add(span);
            if let Some(&next) = children.get(index + 1) {
                let pair_span = span.saturating_add(spans[index + 1]);
                let (x, y, len) = match axis {
                    SplitAxis::Vertical => (cursor, area.y, area.h),
                    SplitAxis::Horizontal => (area.x, cursor, area.w),
                };
                dividers.push(Divider {
                    split,
                    previous: child,
                    next,
                    axis,
                    x,
                    y,
                    len,
                    avail_span: avail,
                    pair_span,
                    visible: sep > 0,
                });
                cursor = cursor.saturating_add(sep);
            }
        }
    }
}
