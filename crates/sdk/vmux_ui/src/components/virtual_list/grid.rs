use std::sync::atomic::{AtomicU64, Ordering};

use crate::cn::cn;
use dioxus::prelude::*;

use super::layout::{VirtualItemHeight, VirtualLayout, VirtualRange, VirtualScrollOffset};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GridVirtualRange {
    pub rows: VirtualRange,
    pub cols: VirtualRange,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridVirtualCell {
    pub row: usize,
    pub col: usize,
    pub offset_top: f64,
    pub offset_left: f64,
    pub height: f64,
    pub width: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridVirtualizer {
    pub rows: VirtualLayout,
    pub cols: VirtualLayout,
}

#[component]
pub fn VirtualGrid(
    row_count: usize,
    row_height: f64,
    col_count: usize,
    col_width: f64,
    render_cell: Callback<GridVirtualCell, Element>,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 640.0)] viewport_width: f64,
    #[props(default = 2)] row_overscan: usize,
    #[props(default = 2)] col_overscan: usize,
    #[props(default)] on_range_change: Option<EventHandler<GridVirtualRange>>,
    #[props(default)] id: String,
    #[props(default)] class: String,
) -> Element {
    let fallback_id = use_hook(|| {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        format!("vmux-vgrid-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
    });
    let effective_id = if id.is_empty() { fallback_id } else { id };
    let mut scroll_top = use_signal(|| 0.0_f64);
    let mut scroll_left = use_signal(|| 0.0_f64);
    let mut measured_height = use_signal(|| viewport_height);
    let mut measured_width = use_signal(|| viewport_width);
    let mut last_range = use_signal(|| None::<GridVirtualRange>);

    let grid = GridVirtualizer {
        rows: VirtualLayout::from((row_count, row_height, row_overscan)),
        cols: VirtualLayout::from((col_count, col_width, col_overscan)),
    };
    let active_height = {
        let value = measured_height();
        if value.is_finite() && value > 0.0 {
            value
        } else {
            viewport_height
        }
    };
    let active_width = {
        let value = measured_width();
        if value.is_finite() && value > 0.0 {
            value
        } else {
            viewport_width
        }
    };
    let range = GridVirtualRange {
        rows: VirtualRange::from((&grid.rows, scroll_top(), active_height)),
        cols: VirtualRange::from((&grid.cols, scroll_left(), active_width)),
    };
    use_effect(use_reactive!(|range| {
        if *last_range.peek() != Some(range) {
            last_range.set(Some(range));
            if let Some(handler) = on_range_change {
                handler.call(range);
            }
        }
    }));
    let row_len = range.rows.end.saturating_sub(range.rows.start);
    let col_len = range.cols.end.saturating_sub(range.cols.start);
    let mut cells = Vec::with_capacity(row_len.saturating_mul(col_len));
    for row in range.rows.start..range.rows.end {
        let offset_top = VirtualScrollOffset::from((&grid.rows, row)).0;
        let height = VirtualItemHeight::from((&grid.rows, row)).0;
        for col in range.cols.start..range.cols.end {
            cells.push(GridVirtualCell {
                row,
                col,
                offset_top,
                offset_left: VirtualScrollOffset::from((&grid.cols, col)).0,
                height,
                width: VirtualItemHeight::from((&grid.cols, col)).0,
            });
        }
    }

    rsx! {
        div {
            id: "{effective_id}",
            role: "grid",
            aria_rowcount: "{row_count}",
            aria_colcount: "{col_count}",
            "data-vmux-virtual-grid": "",
            class: cn(["relative overflow-auto overscroll-contain", class.as_str()]),
            style: "max-height: {viewport_height}px; max-width: {viewport_width}px;",
            onscroll: move |event: Event<ScrollData>| {
                scroll_top.set(event.scroll_top().max(0.0));
                scroll_left.set(event.scroll_left().max(0.0));
                let client_h = f64::from(event.client_height());
                if client_h > 0.0 && (*measured_height.peek() - client_h).abs() >= 1.0 {
                    measured_height.set(client_h);
                }
                let client_w = f64::from(event.client_width());
                if client_w > 0.0 && (*measured_width.peek() - client_w).abs() >= 1.0 {
                    measured_width.set(client_w);
                }
            },
            div {
                class: "relative",
                style: "height: {range.rows.total_height}px; width: {range.cols.total_height}px;",
                for cell in cells {
                    div {
                        key: "{cell.row}-{cell.col}",
                        role: "gridcell",
                        aria_rowindex: "{cell.row + 1}",
                        aria_colindex: "{cell.col + 1}",
                        class: "absolute left-0 top-0 will-change-transform",
                        style: "transform: translate3d({cell.offset_left}px, {cell.offset_top}px, 0); width: {cell.width}px; height: {cell.height}px;",
                        {render_cell.call(cell)}
                    }
                }
            }
        }
    }
}
