use std::collections::BTreeSet;

use super::layout::{VirtualLayout, VirtualListRow, VirtualRange};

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

impl VirtualRangePlan<'_> {
    pub fn extract(self) -> ExtractedVirtualRange {
        let range = self
            .layout
            .visible_range(self.scroll_top, self.viewport_height);
        let count = self.layout.item_count();
        if count == 0 {
            return ExtractedVirtualRange {
                range,
                indices: Vec::new(),
                active_sticky: None,
                sticky_push_offset: 0.0,
            };
        }
        let viewport = if self.viewport_height.is_finite() && self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            0.0
        };
        let max_top = (range.total_height - viewport).max(0.0);
        let top = if self.scroll_top.is_finite() && self.scroll_top > 0.0 {
            self.scroll_top.min(max_top)
        } else {
            0.0
        };
        let mut active_sticky = None;
        let mut next_sticky = None;
        for &sticky in self.sticky_indices {
            if sticky >= count {
                continue;
            }
            let offset = self.layout.item_offset(sticky);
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
                let active_height = self.layout.item_height(active);
                let next_offset = self.layout.item_offset(next);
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
        for &pinned in self.pinned_indices {
            if pinned < count {
                mounted.insert(pinned);
            }
        }
        ExtractedVirtualRange {
            range,
            indices: mounted.into_iter().collect(),
            active_sticky,
            sticky_push_offset,
        }
    }

    pub fn rows(self) -> (ExtractedVirtualRange, Vec<VirtualListRow>) {
        let extracted = self.extract();
        let mut rows = Vec::with_capacity(extracted.indices.len());
        for &index in &extracted.indices {
            rows.push(VirtualListRow {
                index,
                offset_top: self.layout.item_offset(index),
                height: self.layout.item_height(index),
                is_sticky: extracted.active_sticky == Some(index),
                is_pinned: self.pinned_indices.contains(&index),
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

impl ScrollAnchor {
    pub fn compensate_resize(self, item_top: f64, old_height: f64, new_height: f64) -> f64 {
        if !item_top.is_finite() || !old_height.is_finite() || !new_height.is_finite() {
            return 0.0;
        }
        let delta = new_height - old_height;
        let current = if self.scroll_top.is_finite() && self.scroll_top > 0.0 {
            self.scroll_top
        } else {
            0.0
        };
        if delta.abs() < 0.5 || current <= item_top {
            return 0.0;
        }
        delta
    }

    pub fn apply_delta(self, delta: f64, total_height: f64) -> f64 {
        let total = if total_height.is_finite() && total_height > 0.0 {
            total_height
        } else {
            0.0
        };
        let viewport = if self.viewport_height.is_finite() && self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            0.0
        };
        let current = if self.scroll_top.is_finite() && self.scroll_top > 0.0 {
            self.scroll_top
        } else {
            0.0
        };
        let max_top = (total - viewport).max(0.0);
        let raw = current + if delta.is_finite() { delta } else { 0.0 };
        raw.clamp(0.0, max_top)
    }
}
