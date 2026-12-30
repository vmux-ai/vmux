use std::mem;

use super::fenwick::{FenwickSize, FenwickTree};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VirtualAxis {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VirtualScrollAlign {
    #[default]
    Start,
    Center,
    End,
    Auto,
    Nearest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualRange {
    pub start: usize,
    pub end: usize,
    pub total_height: f64,
    pub offset_top: f64,
}

impl From<(&VirtualLayout, f64, f64)> for VirtualRange {
    fn from((layout, scroll_top, viewport_height): (&VirtualLayout, f64, f64)) -> Self {
        if layout.item_count == 0 {
            return Self::default();
        }
        let viewport = if viewport_height.is_finite() && viewport_height > 0.0 {
            viewport_height
        } else {
            0.0
        };
        let total_height = f64::from(layout);
        let max_top = (total_height - viewport).max(0.0);
        let top = if scroll_top.is_finite() && scroll_top > 0.0 {
            scroll_top.min(max_top)
        } else {
            0.0
        };
        let bottom = top + viewport;
        let (raw_start, raw_end) = if layout.tree.is_none() {
            (
                ((top / layout.estimated_height).floor() as usize).min(layout.item_count),
                ((bottom / layout.estimated_height).ceil() as usize).min(layout.item_count),
            )
        } else {
            let start = VirtualIndex::from((layout, top)).0;
            let end = if bottom >= total_height {
                layout.item_count
            } else {
                let last = VirtualIndex::from((layout, bottom)).0;
                if VirtualScrollOffset::from((layout, last)).0 < bottom {
                    (last + 1).min(layout.item_count)
                } else {
                    last.max(start + 1).min(layout.item_count)
                }
            };
            (start, end.max((start + 1).min(layout.item_count)))
        };
        let start = raw_start.saturating_sub(layout.overscan);
        let end = raw_end
            .saturating_add(layout.overscan)
            .min(layout.item_count);
        Self {
            start,
            end,
            total_height,
            offset_top: VirtualScrollOffset::from((layout, start)).0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualListRow {
    pub index: usize,
    pub offset_top: f64,
    pub height: f64,
    pub is_sticky: bool,
    pub is_pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualLayout {
    pub item_count: usize,
    estimated_height: f64,
    overscan: usize,
    tree: Option<FenwickTree>,
}

impl From<(usize, f64, usize)> for VirtualLayout {
    fn from((item_count, item_height, overscan): (usize, f64, usize)) -> Self {
        Self::from((item_count, item_height, overscan, Vec::new()))
    }
}

impl From<(usize, f64, usize, Vec<Option<f64>>)> for VirtualLayout {
    fn from(
        (item_count, estimated_height, overscan, measured_heights): (
            usize,
            f64,
            usize,
            Vec<Option<f64>>,
        ),
    ) -> Self {
        let normalized = FenwickSize::from(estimated_height).0;
        let tree =
            FenwickTree::try_from((item_count, normalized, measured_heights.as_slice())).ok();
        Self {
            item_count,
            estimated_height: normalized,
            overscan,
            tree,
        }
    }
}

impl From<&VirtualLayout> for f64 {
    fn from(layout: &VirtualLayout) -> Self {
        VirtualScrollOffset::from((layout, layout.item_count)).0
    }
}

impl From<(&VirtualLayout, usize)> for VirtualScrollOffset {
    fn from((layout, index): (&VirtualLayout, usize)) -> Self {
        let clamped = index.min(layout.item_count);
        Self(
            layout
                .tree
                .as_ref()
                .map_or(clamped as f64 * layout.estimated_height, |t| {
                    FenwickSize::from((t, clamped)).0
                }),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualItemHeight(pub f64);

impl From<(&VirtualLayout, usize)> for VirtualItemHeight {
    fn from((layout, index): (&VirtualLayout, usize)) -> Self {
        Self(
            layout
                .tree
                .as_ref()
                .and_then(|t| t.values.get(index).copied())
                .unwrap_or(layout.estimated_height),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualIndex(pub usize);

impl From<(&VirtualLayout, f64)> for VirtualIndex {
    fn from((layout, offset): (&VirtualLayout, f64)) -> Self {
        if layout.item_count == 0 || !offset.is_finite() || offset <= 0.0 {
            return Self(0);
        }
        let Some(tree) = &layout.tree else {
            return Self(
                ((offset / layout.estimated_height).floor() as usize).min(layout.item_count - 1),
            );
        };
        let len = tree.values.len();
        let (mut idx, mut acc, mut bit) = (0usize, 0.0_f64, len.next_power_of_two());
        while bit > 0 {
            let next = idx + bit;
            if next <= len && acc + tree.tree[next] <= offset {
                acc += tree.tree[next];
                idx = next;
            }
            bit >>= 1;
        }
        Self(idx.min(len.saturating_sub(1)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualScrollDelta(pub f64);

impl From<(&mut VirtualLayout, usize, f64, f64)> for VirtualScrollDelta {
    fn from((layout, index, height, scroll_top): (&mut VirtualLayout, usize, f64, f64)) -> Self {
        let old = VirtualItemHeight::from((&*layout, index)).0;
        if index >= layout.item_count
            || !height.is_finite()
            || height < 1.0
            || (height - old).abs() < 0.5
        {
            return Self(0.0);
        }
        let item_top = VirtualScrollOffset::from((&*layout, index)).0;
        let (count, est) = (layout.item_count, layout.estimated_height);
        let tree = layout
            .tree
            .get_or_insert_with(|| FenwickTree::from((count, est)));
        *tree += (index, height);
        if scroll_top.is_finite() && scroll_top > item_top {
            Self(tree.values[index] - old)
        } else {
            Self(0.0)
        }
    }
}

impl From<(&mut VirtualLayout, usize, &[Option<f64>])> for VirtualScrollDelta {
    fn from((layout, count, heights): (&mut VirtualLayout, usize, &[Option<f64>])) -> Self {
        if count == 0 {
            return Self(0.0);
        }
        let (prev, est) = (layout.item_count, layout.estimated_height);
        layout.item_count = prev.saturating_add(count);
        if layout.tree.is_none() && FenwickTree::try_from((count, est, heights)).is_err() {
            return Self(count as f64 * est);
        }
        let tree = layout
            .tree
            .get_or_insert_with(|| FenwickTree::from((prev, est)));
        *tree = FenwickTree::from((count, est, heights, tree.values.as_slice()));
        Self(FenwickSize::from((&*tree, count)).0)
    }
}

pub struct VirtualLayoutCount;

impl From<(&mut VirtualLayout, usize)> for VirtualLayoutCount {
    fn from((layout, count): (&mut VirtualLayout, usize)) -> Self {
        if layout.item_count == count {
            return Self;
        }
        layout.item_count = count;
        if let Some(tree) = &mut layout.tree {
            *tree =
                FenwickTree::from((mem::take(&mut tree.values), count, layout.estimated_height));
        }
        Self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualScrollTarget {
    pub index: usize,
    pub current_scroll_top: f64,
    pub viewport_height: f64,
    pub align: VirtualScrollAlign,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualScrollOffset(pub f64);

impl From<(VirtualScrollTarget, &VirtualLayout)> for VirtualScrollOffset {
    fn from((target_spec, layout): (VirtualScrollTarget, &VirtualLayout)) -> Self {
        if layout.item_count == 0 {
            return Self(0.0);
        }
        let target = target_spec.index.min(layout.item_count.saturating_sub(1));
        let item_top = VirtualScrollOffset::from((layout, target)).0;
        let item_height = VirtualItemHeight::from((layout, target)).0;
        let viewport =
            if target_spec.viewport_height.is_finite() && target_spec.viewport_height > 0.0 {
                target_spec.viewport_height
            } else {
                0.0
            };
        let current =
            if target_spec.current_scroll_top.is_finite() && target_spec.current_scroll_top > 0.0 {
                target_spec.current_scroll_top
            } else {
                0.0
            };
        let max_scroll = (f64::from(layout) - viewport).max(0.0);
        let raw = match target_spec.align {
            VirtualScrollAlign::Start => item_top,
            VirtualScrollAlign::Center => item_top - ((viewport - item_height) * 0.5),
            VirtualScrollAlign::End => item_top + item_height - viewport,
            VirtualScrollAlign::Auto | VirtualScrollAlign::Nearest => {
                if item_top < current {
                    item_top
                } else if item_top + item_height > current + viewport {
                    item_top + item_height - viewport
                } else {
                    current
                }
            }
        };
        Self(raw.clamp(0.0, max_scroll))
    }
}
