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

impl VirtualRange {
    pub fn compute(layout: &VirtualLayout, scroll_top: f64, viewport_height: f64) -> Self {
        if layout.item_count == 0 {
            return Self::default();
        }
        let viewport = if viewport_height.is_finite() && viewport_height > 0.0 {
            viewport_height
        } else {
            0.0
        };
        let total_height = layout.total_height();
        let max_top = (total_height - viewport).max(0.0);
        let top = if scroll_top.is_finite() && scroll_top > 0.0 {
            scroll_top.min(max_top)
        } else {
            0.0
        };
        let bottom = top + viewport;
        let (raw_start, raw_end) = match &layout.tree {
            None => (
                ((top / layout.estimated_height).floor() as usize).min(layout.item_count),
                ((bottom / layout.estimated_height).ceil() as usize).min(layout.item_count),
            ),
            Some(tree) => {
                let start = tree.find_index(top);
                let end = if bottom >= total_height {
                    layout.item_count
                } else {
                    let last = tree.find_index(bottom);
                    if tree.prefix_sum(last) < bottom {
                        (last + 1).min(layout.item_count)
                    } else {
                        last.max(start + 1).min(layout.item_count)
                    }
                };
                (start, end.max((start + 1).min(layout.item_count)))
            }
        };
        let start = raw_start.saturating_sub(layout.overscan);
        let end = raw_end
            .saturating_add(layout.overscan)
            .min(layout.item_count);
        Self {
            start,
            end,
            total_height,
            offset_top: layout.item_offset(start),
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
    item_count: usize,
    estimated_height: f64,
    overscan: usize,
    tree: Option<FenwickTree>,
}

impl VirtualLayout {
    pub fn fixed(item_count: usize, item_height: f64, overscan: usize) -> Self {
        Self::variable(item_count, item_height, overscan, Vec::new())
    }

    pub fn variable(
        item_count: usize,
        estimated_height: f64,
        overscan: usize,
        measured_heights: Vec<Option<f64>>,
    ) -> Self {
        let normalized = FenwickSize::from(estimated_height).0;
        let tree = FenwickTree::from_sparse(item_count, normalized, &measured_heights);
        Self {
            item_count,
            estimated_height: normalized,
            overscan,
            tree,
        }
    }

    pub fn item_count(&self) -> usize {
        self.item_count
    }

    pub fn item_height(&self, index: usize) -> f64 {
        self.tree
            .as_ref()
            .and_then(|t| t.get(index))
            .unwrap_or(self.estimated_height)
    }

    pub fn total_height(&self) -> f64 {
        self.tree.as_ref().map_or(
            self.item_count as f64 * self.estimated_height,
            FenwickTree::total,
        )
    }

    pub fn item_offset(&self, index: usize) -> f64 {
        let clamped = index.min(self.item_count);
        self.tree
            .as_ref()
            .map_or(clamped as f64 * self.estimated_height, |t| {
                t.prefix_sum(clamped)
            })
    }

    pub fn index_at_offset(&self, offset: f64) -> usize {
        if self.item_count == 0 || !offset.is_finite() || offset <= 0.0 {
            return 0;
        }
        match &self.tree {
            Some(tree) => tree.find_index(offset),
            None => ((offset / self.estimated_height).floor() as usize).min(self.item_count - 1),
        }
    }

    pub fn visible_range(&self, scroll_top: f64, viewport_height: f64) -> VirtualRange {
        VirtualRange::compute(self, scroll_top, viewport_height)
    }

    pub fn measure_item(&mut self, index: usize, height: f64, scroll_top: f64) -> f64 {
        if index >= self.item_count
            || !height.is_finite()
            || height < 1.0
            || (height - self.item_height(index)).abs() < 0.5
        {
            return 0.0;
        }
        let (item_top, count, est) = (
            self.item_offset(index),
            self.item_count,
            self.estimated_height,
        );
        let delta = self
            .tree
            .get_or_insert_with(|| FenwickTree::filled(count, est))
            .update(index, height);
        if scroll_top.is_finite() && scroll_top > item_top {
            delta
        } else {
            0.0
        }
    }

    pub fn prepend_items(&mut self, count: usize, heights: &[Option<f64>]) -> f64 {
        if count == 0 {
            return 0.0;
        }
        let (prev, est) = (self.item_count, self.estimated_height);
        self.item_count = prev.saturating_add(count);
        if self.tree.is_none() && FenwickTree::from_sparse(count, est, heights).is_none() {
            return count as f64 * est;
        }
        self.tree
            .get_or_insert_with(|| FenwickTree::filled(prev, est))
            .prepend(count, est, heights)
    }

    pub fn set_item_count(&mut self, count: usize) {
        if self.item_count == count {
            return;
        }
        self.item_count = count;
        if let Some(tree) = &mut self.tree {
            tree.resize(count, self.estimated_height);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualScrollTarget {
    pub index: usize,
    pub current_scroll_top: f64,
    pub viewport_height: f64,
    pub align: VirtualScrollAlign,
}

impl VirtualScrollTarget {
    pub fn resolve(self, layout: &VirtualLayout) -> f64 {
        if layout.item_count() == 0 {
            return 0.0;
        }
        let target = self.index.min(layout.item_count().saturating_sub(1));
        let item_top = layout.item_offset(target);
        let item_height = layout.item_height(target);
        let viewport = if self.viewport_height.is_finite() && self.viewport_height > 0.0 {
            self.viewport_height
        } else {
            0.0
        };
        let current = if self.current_scroll_top.is_finite() && self.current_scroll_top > 0.0 {
            self.current_scroll_top
        } else {
            0.0
        };
        let max_scroll = (layout.total_height() - viewport).max(0.0);
        let raw = match self.align {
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
        raw.clamp(0.0, max_scroll)
    }
}
