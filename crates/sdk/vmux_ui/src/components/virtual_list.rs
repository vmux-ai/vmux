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
        Self {
            item_count,
            estimated_height: normalize_height(estimated_height),
            overscan,
            measured_heights,
        }
    }

    pub fn set_measured_height(&mut self, index: usize, height: f64) {
        if index >= self.item_count {
            return;
        }
        if self.measured_heights.len() <= index {
            self.measured_heights.resize(index + 1, None);
        }
        if let Some(slot) = self.measured_heights.get_mut(index) {
            *slot = Some(normalize_height(height));
        }
    }

    pub fn item_height(&self, index: usize) -> f64 {
        self.measured_heights
            .get(index)
            .copied()
            .flatten()
            .map_or(self.estimated_height, normalize_height)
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
        compute_visible_range(self, scroll_top, viewport_height)
    }

    pub fn scroll_offset_for(
        &self,
        index: usize,
        current_scroll_top: f64,
        viewport_height: f64,
        align: VirtualScrollAlign,
    ) -> f64 {
        compute_scroll_offset(self, index, current_scroll_top, viewport_height, align)
    }
}

fn compute_visible_range(
    layout: &VirtualLayout,
    scroll_top: f64,
    viewport_height: f64,
) -> VirtualRange {
    if layout.item_count == 0 {
        return VirtualRange::default();
    }
    let top = sanitize_offset(scroll_top);
    let viewport = sanitize_offset(viewport_height);
    let bottom = top + viewport;
    let total_height = layout.total_height();
    let (raw_start, raw_end) = if layout.measured_heights.is_empty() {
        let start = (top / layout.estimated_height).floor() as usize;
        let end = (bottom / layout.estimated_height).ceil() as usize;
        (start.min(layout.item_count), end.min(layout.item_count))
    } else {
        variable_bounds(layout, top, bottom)
    };
    let start = raw_start.saturating_sub(layout.overscan);
    let end = raw_end
        .saturating_add(layout.overscan)
        .min(layout.item_count);
    let offset_top = layout.item_offset(start);
    VirtualRange {
        start,
        end,
        total_height,
        offset_top,
    }
}

fn compute_scroll_offset(
    layout: &VirtualLayout,
    index: usize,
    current_scroll_top: f64,
    viewport_height: f64,
    align: VirtualScrollAlign,
) -> f64 {
    if layout.item_count == 0 {
        return 0.0;
    }
    let target = index.min(layout.item_count.saturating_sub(1));
    let item_top = layout.item_offset(target);
    let item_height = layout.item_height(target);
    let viewport = sanitize_offset(viewport_height);
    let current = sanitize_offset(current_scroll_top);
    let max_scroll = (layout.total_height() - viewport).max(0.0);
    let raw = match align {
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

fn normalize_height(height: f64) -> f64 {
    if height.is_finite() && height >= 1.0 {
        height
    } else {
        1.0
    }
}

fn sanitize_offset(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn variable_bounds(layout: &VirtualLayout, top: f64, bottom: f64) -> (usize, usize) {
    let mut offset = 0.0;
    let mut start = layout.item_count;
    let mut end = layout.item_count;
    for index in 0..layout.item_count {
        let next = offset + layout.item_height(index);
        if start == layout.item_count && next > top {
            start = index;
        }
        if start != layout.item_count && offset >= bottom {
            end = index;
            break;
        }
        offset = next;
    }
    if start == layout.item_count {
        start = layout.item_count.saturating_sub(1);
    }
    (
        start,
        end.max(start.saturating_add(1).min(layout.item_count)),
    )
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

    if let Some(target_index) = scroll_to_index {
        let desired = Some((target_index, scroll_align));
        if *last_target.peek() != desired {
            let offset = layout.scroll_offset_for(
                target_index,
                *scroll_top.peek(),
                active_viewport,
                scroll_align,
            );
            scroll_top.set(offset);
            last_target.set(desired);
            if !id.is_empty() {
                ScrollIntoView::element_to(&id, offset);
            }
        }
    } else if last_target.peek().is_some() {
        last_target.set(None);
    }

    let range = layout.visible_range(scroll_top(), active_viewport);
    if *last_range.peek() != Some(range) {
        last_range.set(Some(range));
        if let Some(handler) = on_range_change {
            handler.call(range);
        }
    }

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

    let container_id = (!id.is_empty()).then_some(id);
    rsx! {
        div {
            id: container_id,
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
        assert_eq!(bottom.start, 95);
    }

    #[test]
    fn variable_layout_tracks_measured_heights_accurately() {
        let mut layout = VirtualLayout::variable(5, 40.0, 1, vec![None; 5]);
        layout.set_measured_height(0, 100.0);
        layout.set_measured_height(2, 80.0);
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
            layout.scroll_offset_for(0, 50.0, 200.0, VirtualScrollAlign::Center),
            0.0
        );
    }

    #[test]
    fn scroll_offset_respects_alignment_and_clamps_to_max_scroll() {
        let layout = VirtualLayout::fixed(20, 50.0, 2);
        assert_eq!(
            layout.scroll_offset_for(4, 0.0, 200.0, VirtualScrollAlign::Start),
            200.0
        );
        assert_eq!(
            layout.scroll_offset_for(4, 0.0, 200.0, VirtualScrollAlign::Center),
            125.0
        );
        assert_eq!(
            layout.scroll_offset_for(4, 0.0, 200.0, VirtualScrollAlign::End),
            50.0
        );
        assert_eq!(
            layout.scroll_offset_for(4, 150.0, 200.0, VirtualScrollAlign::Nearest),
            150.0
        );
        assert_eq!(
            layout.scroll_offset_for(19, 0.0, 200.0, VirtualScrollAlign::Start),
            800.0
        );
    }
}
