use std::collections::BTreeSet;

use super::layout::{
    VirtualItemHeight, VirtualLayout, VirtualListRow, VirtualRange, VirtualScrollOffset,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExtractedVirtualRange {
    pub range: VirtualRange,
    pub indices: Vec<usize>,
    pub active_sticky: Option<usize>,
    pub sticky_push_offset: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct VirtualRangePlan<'a> {
    pub layout: &'a VirtualLayout,
    pub scroll_top: f64,
    pub viewport_height: f64,
    pub sticky_indices: &'a [usize],
    pub pinned_indices: &'a [usize],
}

impl From<VirtualRangePlan<'_>> for ExtractedVirtualRange {
    fn from(plan: VirtualRangePlan<'_>) -> Self {
        let range = VirtualRange::from((plan.layout, plan.scroll_top, plan.viewport_height));
        let count = plan.layout.item_count;
        if count == 0 {
            return Self {
                range,
                indices: Vec::new(),
                active_sticky: None,
                sticky_push_offset: 0.0,
            };
        }
        let viewport = if plan.viewport_height.is_finite() && plan.viewport_height > 0.0 {
            plan.viewport_height
        } else {
            0.0
        };
        let max_top = (range.total_height - viewport).max(0.0);
        let top = if plan.scroll_top.is_finite() && plan.scroll_top > 0.0 {
            plan.scroll_top.min(max_top)
        } else {
            0.0
        };
        let mut active_sticky = None;
        let mut next_sticky = None;
        for &sticky in plan.sticky_indices {
            if sticky >= count {
                continue;
            }
            let offset = VirtualScrollOffset::from((plan.layout, sticky)).0;
            if offset <= top {
                if active_sticky.is_none_or(|prev| sticky > prev) {
                    active_sticky = Some(sticky);
                }
            } else if next_sticky.is_none_or(|prev| sticky < prev) {
                next_sticky = Some(sticky);
            }
        }
        let sticky_push_offset = match (active_sticky, next_sticky) {
            (Some(active), Some(next)) => {
                let active_height = VirtualItemHeight::from((plan.layout, active)).0;
                let next_offset = VirtualScrollOffset::from((plan.layout, next)).0;
                (next_offset - top - active_height).min(0.0)
            }
            _ => 0.0,
        };
        let mut mounted = BTreeSet::new();
        for index in range.start..range.end {
            mounted.insert(index);
        }
        if let Some(active) = active_sticky {
            mounted.insert(active);
        }
        for &pinned in plan.pinned_indices {
            if pinned < count {
                mounted.insert(pinned);
            }
        }
        Self {
            range,
            indices: mounted.into_iter().collect(),
            active_sticky,
            sticky_push_offset,
        }
    }
}

impl From<VirtualRangePlan<'_>> for (ExtractedVirtualRange, Vec<VirtualListRow>) {
    fn from(plan: VirtualRangePlan<'_>) -> Self {
        let extracted = ExtractedVirtualRange::from(plan);
        let mut rows = Vec::with_capacity(extracted.indices.len());
        for &index in &extracted.indices {
            rows.push(VirtualListRow {
                index,
                offset_top: VirtualScrollOffset::from((plan.layout, index)).0,
                height: VirtualItemHeight::from((plan.layout, index)).0,
                is_sticky: extracted.active_sticky == Some(index),
                is_pinned: plan.pinned_indices.contains(&index),
            });
        }
        (extracted, rows)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollAnchor {
    pub scroll_top: f64,
    pub viewport_height: f64,
}
