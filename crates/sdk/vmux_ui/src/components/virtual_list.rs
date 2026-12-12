use crate::cn::cn;
use crate::components::skeleton::Skeleton;
use crate::scroll::{ScrollIntoView, ScrollPreload};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VirtualScrollAlign {
    #[default]
    Start,
    Center,
    End,
    Nearest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VirtualRange {
    pub start: usize,
    pub end: usize,
    pub total_height: f64,
    pub offset_top: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VirtualListRow {
    pub index: usize,
    pub offset_top: f64,
    pub height: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualLayout {
    item_count: usize,
    estimated_height: f64,
    overscan: usize,
    measured_heights: Vec<Option<f64>>,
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
        let normalized = if estimated_height.is_finite() && estimated_height >= 1.0 {
            estimated_height
        } else {
            1.0
        };
        Self {
            item_count,
            estimated_height: normalized,
            overscan,
            measured_heights,
        }
    }

    pub fn item_height(&self, index: usize) -> f64 {
        match self.measured_heights.get(index).copied().flatten() {
            Some(height) if height.is_finite() && height >= 1.0 => height,
            _ => self.estimated_height,
        }
    }

    pub fn total_height(&self) -> f64 {
        self.item_offset(self.item_count)
    }

    pub fn item_offset(&self, index: usize) -> f64 {
        let clamped = index.min(self.item_count);
        if self.measured_heights.is_empty() {
            return clamped as f64 * self.estimated_height;
        }
        (0..clamped).map(|current| self.item_height(current)).sum()
    }

    pub fn visible_range(&self, scroll_top: f64, viewport_height: f64) -> VirtualRange {
        if self.item_count == 0 {
            return VirtualRange::default();
        }
        let viewport = if viewport_height.is_finite() && viewport_height > 0.0 {
            viewport_height
        } else {
            0.0
        };
        let total_height = self.total_height();
        let max_top = (total_height - viewport).max(0.0);
        let top = if scroll_top.is_finite() && scroll_top > 0.0 {
            scroll_top.min(max_top)
        } else {
            0.0
        };
        let bottom = top + viewport;
        let (raw_start, raw_end) = if self.measured_heights.is_empty() {
            let start = (top / self.estimated_height).floor() as usize;
            let end = (bottom / self.estimated_height).ceil() as usize;
            (start.min(self.item_count), end.min(self.item_count))
        } else {
            let mut offset = 0.0;
            let mut start = self.item_count;
            let mut end = self.item_count;
            for index in 0..self.item_count {
                let next = offset + self.item_height(index);
                if start == self.item_count && next > top {
                    start = index;
                }
                if start != self.item_count && offset >= bottom {
                    end = index;
                    break;
                }
                offset = next;
            }
            if start == self.item_count {
                start = self.item_count.saturating_sub(1);
            }
            (start, end.max(start.saturating_add(1).min(self.item_count)))
        };
        let start = raw_start.saturating_sub(self.overscan);
        let end = raw_end.saturating_add(self.overscan).min(self.item_count);
        let offset_top = self.item_offset(start);
        VirtualRange {
            start,
            end,
            total_height,
            offset_top,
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
        if layout.item_count == 0 {
            return 0.0;
        }
        let target = self.index.min(layout.item_count.saturating_sub(1));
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
            VirtualScrollAlign::Nearest => {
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

#[component]
pub fn VirtualList(
    item_count: usize,
    item_height: f64,
    render_row: Callback<VirtualListRow, Element>,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 4)] overscan: usize,
    #[props(default)] measured_heights: Vec<Option<f64>>,
    #[props(default)] scroll_to_index: Option<usize>,
    #[props(default)] scroll_align: VirtualScrollAlign,
    #[props(default)] has_more: bool,
    #[props(default)] loading_more: bool,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
    #[props(default)] on_range_change: Option<EventHandler<VirtualRange>>,
    #[props(default)] header: Option<Element>,
    #[props(default)] footer: Option<Element>,
    #[props(default)] empty: Option<Element>,
    #[props(default)] id: String,
    #[props(default)] class: String,
) -> Element {
    let fallback_id = use_hook(|| {
        static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        format!(
            "vmux-vlist-{}",
            NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        )
    });
    let effective_id = if id.is_empty() { fallback_id } else { id };
    let mut scroll_top = use_signal(|| 0.0_f64);
    let mut measured_viewport = use_signal(|| viewport_height);
    let mut last_target = use_signal(|| None::<(usize, VirtualScrollAlign)>);
    let mut last_range = use_signal(|| None::<VirtualRange>);

    let layout = if measured_heights.is_empty() {
        VirtualLayout::fixed(item_count, item_height, overscan)
    } else {
        VirtualLayout::variable(item_count, item_height, overscan, measured_heights)
    };

    let active_viewport = {
        let measured = measured_viewport();
        if measured.is_finite() && measured > 0.0 {
            measured
        } else {
            viewport_height
        }
    };

    let target_layout = layout.clone();
    let target_id = effective_id.clone();
    use_effect(use_reactive!(|(
        scroll_to_index,
        scroll_align,
        item_count,
        active_viewport,
    )| {
        let _ = item_count;
        if let Some(target_index) = scroll_to_index {
            let desired = Some((target_index, scroll_align));
            if *last_target.peek() != desired {
                let offset = VirtualScrollTarget {
                    index: target_index,
                    current_scroll_top: *scroll_top.peek(),
                    viewport_height: active_viewport,
                    align: scroll_align,
                }
                .resolve(&target_layout);
                scroll_top.set(offset);
                last_target.set(desired);
                ScrollIntoView::element_to(&target_id, offset);
            }
        } else if last_target.peek().is_some() {
            last_target.set(None);
        }
    }));

    let range = layout.visible_range(scroll_top(), active_viewport);
    use_effect(use_reactive!(|range| {
        if *last_range.peek() != Some(range) {
            last_range.set(Some(range));
            if let Some(handler) = on_range_change {
                handler.call(range);
            }
        }
    }));

    let mut rows = Vec::with_capacity(range.end.saturating_sub(range.start));
    let mut row_offset = range.offset_top;
    for index in range.start..range.end {
        let height = layout.item_height(index);
        rows.push(VirtualListRow {
            index,
            offset_top: row_offset,
            height,
        });
        row_offset += height;
    }

    rsx! {
        div {
            id: "{effective_id}",
            "data-vmux-virtual-list": "",
            "data-vmux-virtual-start": "{range.start}",
            "data-vmux-virtual-end": "{range.end}",
            "data-vmux-virtual-total": "{item_count}",
            class: cn(["relative overflow-y-auto overscroll-contain", class.as_str()]),
            style: "max-height: {viewport_height}px;",
            onscroll: move |event: Event<ScrollData>| {
                scroll_top.set(event.scroll_top().max(0.0));
                let client = f64::from(event.client_height());
                if client > 0.0 && (*measured_viewport.peek() - client).abs() >= 1.0 {
                    measured_viewport.set(client);
                }
                if has_more
                    && !loading_more
                    && ScrollPreload::LIST.reached(&event)
                    && let Some(handler) = on_load_more
                {
                    handler.call(());
                }
            },
            if let Some(header_el) = header {
                div { class: "sticky top-0 z-10", {header_el} }
            }
            if item_count == 0 {
                if let Some(empty_el) = empty {
                    {empty_el}
                }
            } else {
                div {
                    class: "relative w-full",
                    style: "height: {range.total_height}px;",
                    div {
                        class: "absolute inset-x-0 top-0 will-change-transform",
                        style: "transform: translateY({range.offset_top}px);",
                        for row in rows {
                            div {
                                key: "{row.index}",
                                "data-vmux-virtual-index": "{row.index}",
                                {render_row.call(row)}
                            }
                        }
                    }
                }
            }
            if loading_more {
                div { class: "space-y-2 p-3",
                    for index in 0..3 {
                        Skeleton { key: "virtual-skeleton-{index}", class: "h-7 w-full" }
                    }
                }
            }
            if let Some(footer_el) = footer {
                {footer_el}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_layout_windows_with_overscan_and_clamps_bounds() {
        let layout = VirtualLayout::fixed(100, 40.0, 2);
        assert_eq!(layout.total_height(), 4000.0);

        let top = layout.visible_range(0.0, 200.0);
        assert_eq!(top.start, 0);
        assert_eq!(top.end, 7);
        assert_eq!(top.offset_top, 0.0);

        let middle = layout.visible_range(1000.0, 200.0);
        assert_eq!(middle.start, 23);
        assert_eq!(middle.end, 32);
        assert_eq!(middle.offset_top, 920.0);

        let bottom = layout.visible_range(3900.0, 200.0);
        assert_eq!(bottom.end, 100);
        assert_eq!(bottom.start, 93);

        let beyond = layout.visible_range(99_999.0, 200.0);
        assert_eq!(beyond.end, 100);
        assert_eq!(beyond.start, 93);
    }

    #[test]
    fn variable_layout_tracks_measured_heights_accurately() {
        let layout =
            VirtualLayout::variable(5, 40.0, 1, vec![Some(100.0), None, Some(80.0), None, None]);
        assert_eq!(layout.total_height(), 300.0);
        assert_eq!(layout.item_offset(1), 100.0);
        assert_eq!(layout.item_offset(2), 140.0);
        assert_eq!(layout.item_offset(3), 220.0);

        let range = layout.visible_range(150.0, 90.0);
        assert_eq!(range.start, 1);
        assert_eq!(range.end, 5);
        assert_eq!(range.offset_top, 100.0);
    }

    #[test]
    fn empty_layout_returns_zero_range_and_zero_scroll_offset() {
        let layout = VirtualLayout::fixed(0, 40.0, 3);
        assert_eq!(layout.visible_range(50.0, 200.0), VirtualRange::default());
        assert_eq!(
            VirtualScrollTarget {
                index: 0,
                current_scroll_top: 50.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Center,
            }
            .resolve(&layout),
            0.0
        );
    }

    #[test]
    fn scroll_offset_respects_alignment_and_clamps_to_max_scroll() {
        let layout = VirtualLayout::fixed(20, 50.0, 2);
        assert_eq!(
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Start,
            }
            .resolve(&layout),
            200.0
        );
        assert_eq!(
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Center,
            }
            .resolve(&layout),
            125.0
        );
        assert_eq!(
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::End,
            }
            .resolve(&layout),
            50.0
        );
        assert_eq!(
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 150.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Nearest,
            }
            .resolve(&layout),
            150.0
        );
        assert_eq!(
            VirtualScrollTarget {
                index: 19,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Start,
            }
            .resolve(&layout),
            800.0
        );
    }
}
