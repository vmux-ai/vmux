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
        let avail = total_span.saturating_sub(sep.saturating_mul(sep_count));
        let mut remaining = avail;
        let mut spans = Vec::with_capacity(children.len());
        for (index, &weight) in weights.iter().enumerate() {
            let is_last = index + 1 == children.len();
            let rest = (children.len() - index - 1) as u16;
            let proportional = (f32::from(avail) * (weight / total_weight)).round() as u16;
            let span = if remaining == 0 {
                0
            } else if is_last {
                remaining
            } else if remaining >= min_span.saturating_mul(rest.saturating_add(1)) {
                let max_span = remaining.saturating_sub(min_span.saturating_mul(rest));
                proportional.clamp(min_span, max_span)
            } else if remaining > rest {
                let max_span = remaining.saturating_sub(rest);
                proportional.clamp(1, max_span)
            } else {
                1
            };
            spans.push(span);
            remaining = remaining.saturating_sub(span);
        }
        let (mut cursor, area_end) = match axis {
            SplitAxis::Vertical => (area.x, area.x.saturating_add(area.w)),
            SplitAxis::Horizontal => (area.y, area.y.saturating_add(area.h)),
        };
        for (index, (&child, &span)) in children.iter().zip(&spans).enumerate() {
            let clamped_cursor = cursor.min(area_end);
            let clamped_span = span.min(area_end.saturating_sub(clamped_cursor));
            let child_rect = match axis {
                SplitAxis::Vertical => Rect {
                    x: clamped_cursor,
                    y: area.y,
                    w: clamped_span,
                    h: area.h,
                },
                SplitAxis::Horizontal => Rect {
                    x: area.x,
                    y: clamped_cursor,
                    w: area.w,
                    h: clamped_span,
                },
            };
            self.layout_pane_subtree(child, child_rect, pane_gap, rects, dividers);
            cursor = clamped_cursor.saturating_add(clamped_span);
            if let Some(&next) = children.get(index + 1) {
                let pair_span = clamped_span.saturating_add(spans[index + 1]);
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
                    visible: sep > 0 && cursor < area_end,
                });
                cursor = cursor.saturating_add(sep).min(area_end);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::SystemState;
    use bevy::prelude::*;
    use vmux_flex::Node;
    use vmux_layout::pane::{Pane, PaneSplit, PaneSplitDirection};

    use super::{Rect, *};

    #[test]
    fn split_children_stay_within_area_bounds_when_avail_less_than_children() {
        let mut world = World::new();
        let split_v = world
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Row,
                },
            ))
            .id();
        let v_children: Vec<Entity> = (0..4)
            .map(|_| {
                world
                    .spawn((
                        Pane,
                        Node {
                            flex_grow: 1.0,
                            ..Default::default()
                        },
                        ChildOf(split_v),
                    ))
                    .id()
            })
            .collect();
        let split_h = world
            .spawn((
                Pane,
                PaneSplit {
                    direction: PaneSplitDirection::Column,
                },
            ))
            .id();
        let h_children: Vec<Entity> = (0..4)
            .map(|_| {
                world
                    .spawn((
                        Pane,
                        Node {
                            flex_grow: 1.0,
                            ..Default::default()
                        },
                        ChildOf(split_h),
                    ))
                    .id()
            })
            .collect();

        let mut state: SystemState<LayoutProjection> = SystemState::new(&mut world);
        let projection = state.get(&world).unwrap();

        for (split, children, axis, area, pane_gap) in [
            (
                split_v,
                &v_children,
                SplitAxis::Vertical,
                Rect {
                    x: 1,
                    y: 1,
                    w: 5,
                    h: 10,
                },
                false,
            ),
            (
                split_v,
                &v_children,
                SplitAxis::Vertical,
                Rect {
                    x: 2,
                    y: 2,
                    w: 2,
                    h: 10,
                },
                false,
            ),
            (
                split_h,
                &h_children,
                SplitAxis::Horizontal,
                Rect {
                    x: 1,
                    y: 1,
                    w: 10,
                    h: 2,
                },
                true,
            ),
        ] {
            let mut rects = Vec::new();
            let mut dividers = Vec::new();
            projection.layout_split_children(
                split,
                children,
                axis,
                area,
                pane_gap,
                &mut rects,
                &mut dividers,
            );
            assert_eq!(rects.len(), children.len());
            for (_, rect) in &rects {
                assert!(rect.x >= area.x);
                assert!(rect.y >= area.y);
                assert!(rect.x + rect.w <= area.x + area.w);
                assert!(rect.y + rect.h <= area.y + area.h);
            }
        }
    }
}
