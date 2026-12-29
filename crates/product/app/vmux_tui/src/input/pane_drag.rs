use std::ops::Range;

use crate::render::HitMap;
use crate::session::{PaneDragTarget, PaneResizeDrag, TuiModals};
use crate::world::{LayoutProjection, SplitAxis};

use super::MouseEvent;

impl TuiModals<'_, '_> {
    pub(super) fn start_pane_drag(
        mouse: &MouseEvent,
        hits: &HitMap,
        projection: &LayoutProjection,
        pane_drag: &mut PaneResizeDrag,
    ) -> bool {
        pane_drag.targets.clear();
        let mut has_vertical = false;
        let mut has_horizontal = false;
        for pass in 0..2 {
            if pass == 1 && !has_vertical && !has_horizontal {
                break;
            }
            for &div in &hits.dividers {
                match div.axis {
                    SplitAxis::Vertical if has_vertical => continue,
                    SplitAxis::Horizontal if has_horizontal => continue,
                    _ => {}
                }
                let matched = if pass == 0 {
                    let (cols, rows) = <(Range<u32>, Range<u32>)>::from(div);
                    cols.contains(&u32::from(mouse.col)) && rows.contains(&u32::from(mouse.row))
                } else {
                    <[Option<(u16, u16)>; 2]>::from(div).contains(&Some((mouse.col, mouse.row)))
                };
                if !matched {
                    continue;
                }
                let Some((previous_grow, next_grow, total_weight)) =
                    projection.split_weights(div.split, div.previous, div.next, div.axis)
                else {
                    continue;
                };
                let (base_min, start_pos) = match (div.axis, div.visible) {
                    (SplitAxis::Vertical, true) => (4, mouse.col),
                    (SplitAxis::Vertical, false) => (6, mouse.col),
                    (SplitAxis::Horizontal, true) => (2, mouse.row),
                    (SplitAxis::Horizontal, false) => (4, mouse.row),
                };
                let min_cells = base_min.min((div.pair_span / 2).max(1));
                pane_drag.targets.push(PaneDragTarget {
                    split: div.split,
                    previous: div.previous,
                    next: div.next,
                    axis: div.axis,
                    start_pos,
                    avail_span: div.avail_span,
                    min_cells,
                    total_weight,
                    previous_grow,
                    next_grow,
                });
                match div.axis {
                    SplitAxis::Vertical => has_vertical = true,
                    SplitAxis::Horizontal => has_horizontal = true,
                }
            }
        }
        !pane_drag.targets.is_empty()
    }
}
