use std::sync::atomic::{AtomicU64, Ordering};

use crate::cn::cn;
use crate::components::skeleton::Skeleton;
#[cfg(feature = "tui")]
use crate::primitives::ScrollView;
use crate::scroll::{PreloadDecision, ScrollPreload};
#[cfg(feature = "tui")]
use crate::surface::{Renderer, SurfaceRole, SurfaceSize, use_renderer};
use crate::transport::HostEffect;
use dioxus::prelude::*;

pub use extract::{ExtractedVirtualRange, ScrollAnchor, VirtualRangePlan};
pub use fenwick::FenwickTree;
pub use grid::{GridVirtualCell, GridVirtualRange, GridVirtualizer, VirtualGrid};
pub use layout::{
    VirtualAxis, VirtualIndex, VirtualItemHeight, VirtualLayout, VirtualLayoutCount,
    VirtualListRow, VirtualRange, VirtualScrollAlign, VirtualScrollDelta, VirtualScrollOffset,
    VirtualScrollTarget,
};

mod extract;
mod fenwick;
mod grid;
mod layout;

#[cfg(test)]
mod tests;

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
    #[props(default)] measure_dynamic: bool,
    #[props(default)] sticky_indices: Vec<usize>,
    #[props(default)] pinned_indices: Vec<usize>,
    #[props(default)] preload: Option<ScrollPreload>,
    #[props(default = 3)] skeleton_tail_count: usize,
    #[props(default)] role: String,
    #[props(default)] item_role: String,
    #[props(default)] horizontal: bool,
    #[props(default)] prepend_delta: Option<(u64, usize)>,
) -> Element {
    let fallback_id = use_hook(|| {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        format!("vmux-vlist-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed))
    });
    let effective_id = if id.is_empty() { fallback_id } else { id };
    let mut scroll_offset = use_signal(|| 0.0_f64);
    let mut measured_viewport = use_signal(|| viewport_height);
    let mut last_target = use_signal(|| None::<(usize, VirtualScrollAlign)>);
    let mut last_range = use_signal(|| None::<VirtualRange>);
    let mut last_prepend_rev = use_signal(|| 0_u64);
    let mut dynamic_layout = use_signal(|| {
        if measured_heights.is_empty() {
            VirtualLayout::from((item_count, item_height, overscan))
        } else {
            VirtualLayout::from((item_count, item_height, overscan, measured_heights.clone()))
        }
    });

    let active_viewport = {
        let measured = measured_viewport();
        if measured.is_finite() && measured > 0.0 {
            measured
        } else {
            viewport_height
        }
    };

    let sync_id = effective_id.clone();
    let sync_measured = measured_heights.clone();
    use_effect(use_reactive!(|(
        item_count,
        item_height,
        overscan,
        measure_dynamic,
        prepend_delta,
        active_viewport,
    )| {
        if !sync_measured.is_empty() {
            dynamic_layout.set(VirtualLayout::from((
                item_count,
                item_height,
                overscan,
                sync_measured.clone(),
            )));
            return;
        }
        if !measure_dynamic && prepend_delta.is_none() {
            dynamic_layout.set(VirtualLayout::from((item_count, item_height, overscan)));
            return;
        }
        if let Some((rev, count)) = prepend_delta
            && rev > *last_prepend_rev.peek()
        {
            last_prepend_rev.set(rev);
            let mut layout = dynamic_layout.write();
            let delta = VirtualScrollDelta::from((&mut *layout, count, [].as_slice())).0;
            let _ = VirtualLayoutCount::from((&mut *layout, item_count));
            let total = f64::from(&*layout);
            drop(layout);
            if delta > 0.0 {
                let total_h = if total.is_finite() && total > 0.0 {
                    total
                } else {
                    0.0
                };
                let viewport = if active_viewport.is_finite() && active_viewport > 0.0 {
                    active_viewport
                } else {
                    0.0
                };
                let current = *scroll_offset.peek();
                let current = if current.is_finite() && current > 0.0 {
                    current
                } else {
                    0.0
                };
                let max_top = (total_h - viewport).max(0.0);
                let next_offset =
                    (current + if delta.is_finite() { delta } else { 0.0 }).clamp(0.0, max_top);
                scroll_offset.set(next_offset);
                if !horizontal {
                    let _ = bool::from(HostEffect::ScrollTo {
                        element: sync_id.clone(),
                        top: next_offset.max(0.0),
                    });
                }
            }
            return;
        }
        let _ = VirtualLayoutCount::from((&mut *dynamic_layout.write(), item_count));
    }));

    let layout = if measure_dynamic || prepend_delta.is_some() {
        let mut current = dynamic_layout.read().clone();
        let _ = VirtualLayoutCount::from((&mut current, item_count));
        current
    } else if measured_heights.is_empty() {
        VirtualLayout::from((item_count, item_height, overscan))
    } else {
        VirtualLayout::from((item_count, item_height, overscan, measured_heights))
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
                let offset = VirtualScrollOffset::from((
                    VirtualScrollTarget {
                        index: target_index,
                        current_scroll_top: *scroll_offset.peek(),
                        viewport_height: active_viewport,
                        align: scroll_align,
                    },
                    &target_layout,
                ))
                .0;
                scroll_offset.set(offset);
                last_target.set(desired);
                if !horizontal {
                    let _ = bool::from(HostEffect::ScrollTo {
                        element: target_id.clone(),
                        top: offset.max(0.0),
                    });
                }
            }
        } else if last_target.peek().is_some() {
            last_target.set(None);
        }
    }));

    let (extracted, rows): (ExtractedVirtualRange, Vec<VirtualListRow>) = VirtualRangePlan {
        layout: &layout,
        scroll_top: scroll_offset(),
        viewport_height: active_viewport,
        sticky_indices: &sticky_indices,
        pinned_indices: &pinned_indices,
    }
    .into();
    let range = extracted.range;
    let sticky_push = extracted.sticky_push_offset;

    use_effect(use_reactive!(|range| {
        if *last_range.peek() != Some(range) {
            last_range.set(Some(range));
            if let Some(handler) = on_range_change {
                handler.call(range);
            }
        }
    }));

    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            ScrollView {
                id: Some(effective_id),
                width: SurfaceSize::Fill,
                height: SurfaceSize::Fill,
                flex_grow: 1.0,
                role: SurfaceRole::Surface,
                if let Some(header_el) = header {
                    {header_el}
                }
                if item_count == 0 {
                    if let Some(empty_el) = empty {
                        {empty_el}
                    }
                } else {
                    for row in rows {
                        {render_row.call(row)}
                    }
                }
                if let Some(footer_el) = footer {
                    {footer_el}
                }
            }
        };
    }

    let preload_cfg = preload.unwrap_or(ScrollPreload::LIST);
    let container_overflow = if horizontal {
        "relative overflow-x-auto overscroll-contain"
    } else {
        "relative overflow-y-auto overscroll-contain"
    };
    let container_style = if horizontal {
        format!("max-width: {viewport_height}px;")
    } else {
        format!("max-height: {viewport_height}px;")
    };
    let spacer_style = if horizontal {
        format!("width: {}px;", range.total_height)
    } else {
        format!("height: {}px;", range.total_height)
    };
    let spacer_class = if horizontal {
        "relative h-full"
    } else {
        "relative w-full"
    };
    let resize_id = effective_id.clone();
    let scroll_layout = layout.clone();

    rsx! {
        div {
            id: "{effective_id}",
            role: (!role.is_empty()).then_some(role.as_str()),
            "data-vmux-virtual-list": "",
            "data-vmux-virtual-start": "{range.start}",
            "data-vmux-virtual-end": "{range.end}",
            "data-vmux-virtual-total": "{item_count}",
            class: cn([container_overflow, class.as_str()]),
            style: "{container_style}",
            onscroll: move |event: Event<ScrollData>| {
                let next_offset = if horizontal {
                    event.scroll_left().max(0.0)
                } else {
                    event.scroll_top().max(0.0)
                };
                scroll_offset.set(next_offset);
                let client = if horizontal {
                    f64::from(event.client_width())
                } else {
                    f64::from(event.client_height())
                };
                let effective_viewport = if client > 0.0 {
                    if (*measured_viewport.peek() - client).abs() >= 1.0 {
                        measured_viewport.set(client);
                    }
                    client
                } else {
                    active_viewport
                };
                let next_range = VirtualRange::from((&scroll_layout, next_offset, effective_viewport));
                if *last_range.peek() != Some(next_range) {
                    last_range.set(Some(next_range));
                    if let Some(handler) = on_range_change {
                        handler.call(next_range);
                    }
                }
                let total_scroll = if horizontal {
                    f64::from(event.scroll_width())
                } else {
                    f64::from(event.scroll_height())
                };
                if PreloadDecision::from((
                    preload_cfg,
                    next_offset,
                    client,
                    total_scroll,
                    has_more,
                    loading_more,
                ))
                .0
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
                    class: "{spacer_class}",
                    style: "{spacer_style}",
                    for row in rows {
                        {
                            let row_index = row.index;
                            let row_resize_id = resize_id.clone();
                            let row_class = if row.is_sticky {
                                if horizontal {
                                    "sticky left-0 z-10 will-change-transform"
                                } else {
                                    "sticky top-0 z-10 will-change-transform"
                                }
                            } else if horizontal {
                                "absolute inset-y-0 left-0 will-change-transform"
                            } else {
                                "absolute inset-x-0 top-0 will-change-transform"
                            };
                            let row_style = if row.is_sticky {
                                if horizontal {
                                    format!("transform: translateX({sticky_push}px);")
                                } else {
                                    format!("transform: translateY({sticky_push}px);")
                                }
                            } else if horizontal {
                                format!("transform: translateX({}px);", row.offset_top)
                            } else {
                                format!("transform: translateY({}px);", row.offset_top)
                            };
                            rsx! {
                                div {
                                    key: "{row_index}",
                                    role: (!item_role.is_empty()).then_some(item_role.as_str()),
                                    aria_setsize: "{item_count}",
                                    aria_posinset: "{row_index + 1}",
                                    "data-vmux-virtual-index": "{row_index}",
                                    "data-vmux-virtual-sticky": row.is_sticky.then_some("true"),
                                    "data-vmux-virtual-pinned": row.is_pinned.then_some("true"),
                                    class: "{row_class}",
                                    style: "{row_style}",
                                    onresize: move |event: Event<ResizeData>| {
                                        if !measure_dynamic {
                                            return;
                                        }
                                        let Ok(size) = event.get_border_box_size() else {
                                            return;
                                        };
                                        let measured = if horizontal { size.width } else { size.height };
                                        let current_offset = *scroll_offset.peek();
                                        let (delta, total) = {
                                            let mut layout = dynamic_layout.write();
                                            let d = VirtualScrollDelta::from((
                                                &mut *layout,
                                                row_index,
                                                measured,
                                                current_offset,
                                            ))
                                            .0;
                                            (d, f64::from(&*layout))
                                        };
                                        if delta.abs() >= 0.5 {
                                            let total_h = if total.is_finite() && total > 0.0 {
                                                total
                                            } else {
                                                0.0
                                            };
                                            let viewport = if active_viewport.is_finite()
                                                && active_viewport > 0.0
                                            {
                                                active_viewport
                                            } else {
                                                0.0
                                            };
                                            let current = if current_offset.is_finite()
                                                && current_offset > 0.0
                                            {
                                                current_offset
                                            } else {
                                                0.0
                                            };
                                            let max_top = (total_h - viewport).max(0.0);
                                            let next_offset = (current
                                                + if delta.is_finite() { delta } else { 0.0 })
                                            .clamp(0.0, max_top);
                                            scroll_offset.set(next_offset);
                                            if !horizontal {
                                                let _ = bool::from(HostEffect::ScrollTo {
                                                    element: row_resize_id.clone(),
                                                    top: next_offset.max(0.0),
                                                });
                                            }
                                        }
                                    },
                                    {render_row.call(row)}
                                }
                            }
                        }
                    }
                }
            }
            if loading_more && skeleton_tail_count > 0 {
                div {
                    class: "space-y-2 p-3",
                    "data-vmux-virtual-skeleton": "",
                    for index in 0..skeleton_tail_count {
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
