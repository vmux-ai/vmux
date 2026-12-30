use super::*;
use crate::scroll::{PreloadDecision, PreloadThreshold, ScrollPreload};

#[test]
fn fixed_layout_windows_with_overscan_and_clamps_bounds() {
    let layout = VirtualLayout::from((100, 40.0, 2));
    assert_eq!(f64::from(&layout), 4000.0);

    let top = VirtualRange::from((&layout, 0.0, 200.0));
    assert_eq!(top.start, 0);
    assert_eq!(top.end, 7);
    assert_eq!(top.offset_top, 0.0);

    let middle = VirtualRange::from((&layout, 1000.0, 200.0));
    assert_eq!(middle.start, 23);
    assert_eq!(middle.end, 32);
    assert_eq!(middle.offset_top, 920.0);

    let bottom = VirtualRange::from((&layout, 3900.0, 200.0));
    assert_eq!(bottom.end, 100);
    assert_eq!(bottom.start, 93);

    let beyond = VirtualRange::from((&layout, 99_999.0, 200.0));
    assert_eq!(beyond.end, 100);
    assert_eq!(beyond.start, 93);
}

#[test]
fn variable_layout_tracks_measured_heights_accurately() {
    let layout = VirtualLayout::from((5, 40.0, 1, vec![Some(100.0), None, Some(80.0), None, None]));
    assert_eq!(f64::from(&layout), 300.0);
    assert_eq!(VirtualScrollOffset::from((&layout, 1)).0, 100.0);
    assert_eq!(VirtualScrollOffset::from((&layout, 2)).0, 140.0);
    assert_eq!(VirtualScrollOffset::from((&layout, 3)).0, 220.0);

    let range = VirtualRange::from((&layout, 150.0, 90.0));
    assert_eq!(range.start, 1);
    assert_eq!(range.end, 5);
    assert_eq!(range.offset_top, 100.0);
}

#[test]
fn fenwick_tree_handles_ten_thousand_variable_rows_accurately() {
    let count = 12_000usize;
    let measured: Vec<Option<f64>> = (0..count)
        .map(|i| Some(24.0 + ((i * 37) % 91) as f64))
        .collect();
    let mut layout = VirtualLayout::from((count, 32.0, 3, measured.clone()));

    let mut expected_prefix = Vec::with_capacity(count + 1);
    expected_prefix.push(0.0_f64);
    for h in &measured {
        let prev = *expected_prefix.last().unwrap();
        expected_prefix.push(prev + h.unwrap());
    }

    assert!((f64::from(&layout) - expected_prefix[count]).abs() < 1e-6);
    for probe in [0, 1, 7, 128, 1024, 5432, 9999, 11_999, 12_000] {
        assert!(
            (VirtualScrollOffset::from((&layout, probe)).0 - expected_prefix[probe]).abs() < 1e-6,
            "mismatch at {probe}"
        );
    }

    for probe in [0, 1, 63, 500, 4321, 9876, 11_999] {
        let mid_offset = expected_prefix[probe] + 0.5;
        assert_eq!(VirtualIndex::from((&layout, mid_offset)).0, probe);
    }

    let delta = VirtualScrollDelta::from((&mut layout, 500, 200.0, expected_prefix[500] + 100.0)).0;
    let old_h = measured[500].unwrap();
    assert!((delta - (200.0 - old_h)).abs() < 1e-6);
    assert!((f64::from(&layout) - (expected_prefix[count] + delta)).abs() < 1e-6);
    assert!(
        (VirtualScrollOffset::from((&layout, 501)).0 - (expected_prefix[501] + delta)).abs() < 1e-6
    );

    let range = VirtualRange::from((&layout, expected_prefix[8000] + delta, 400.0));
    assert!(range.start <= 8000);
    assert!(range.end > 8000);
}

#[test]
fn above_viewport_resize_returns_scroll_anchor_delta_and_below_returns_zero() {
    let mut layout = VirtualLayout::from((50, 40.0, 2));

    let below_delta = VirtualScrollDelta::from((&mut layout, 10, 120.0, 200.0)).0;
    assert_eq!(below_delta, 0.0);
    assert_eq!(VirtualItemHeight::from((&layout, 10)).0, 120.0);

    let at_top_delta = VirtualScrollDelta::from((&mut layout, 0, 90.0, 0.0)).0;
    assert_eq!(at_top_delta, 0.0);
    assert_eq!(VirtualItemHeight::from((&layout, 0)).0, 90.0);

    let above_expand = VirtualScrollDelta::from((&mut layout, 2, 100.0, 300.0)).0;
    assert_eq!(above_expand, 60.0);

    let above_shrink = VirtualScrollDelta::from((&mut layout, 2, 30.0, 360.0)).0;
    assert_eq!(above_shrink, -70.0);
    assert_eq!(
        (360.0 + above_shrink).clamp(0.0, (f64::from(&layout) - 200.0).max(0.0)),
        290.0
    );
}

#[test]
fn top_prepend_shifts_measured_heights_and_returns_exact_scroll_anchor_delta() {
    let mut layout = VirtualLayout::from((10, 40.0, 2));
    assert_eq!(
        VirtualScrollDelta::from((&mut layout, 1, 100.0, 0.0)).0,
        0.0
    );
    assert_eq!(VirtualItemHeight::from((&layout, 1)).0, 100.0);

    let delta =
        VirtualScrollDelta::from((&mut layout, 3, [Some(50.0), None, Some(70.0)].as_slice())).0;
    assert_eq!(delta, 160.0);
    assert_eq!(layout.item_count, 13);
    assert_eq!(VirtualItemHeight::from((&layout, 0)).0, 50.0);
    assert_eq!(VirtualItemHeight::from((&layout, 1)).0, 40.0);
    assert_eq!(VirtualItemHeight::from((&layout, 2)).0, 70.0);
    assert_eq!(VirtualItemHeight::from((&layout, 4)).0, 100.0);

    let mut fixed = VirtualLayout::from((5, 30.0, 1));
    let fixed_delta = VirtualScrollDelta::from((&mut fixed, 4, [].as_slice())).0;
    assert_eq!(fixed_delta, 120.0);
    assert_eq!(fixed.item_count, 9);
    assert_eq!(f64::from(&fixed), 270.0);
}

#[test]
fn sticky_header_extraction_keeps_active_header_mounted_and_computes_push_offset() {
    let layout = VirtualLayout::from((40, 40.0, 1));
    let sticky = [0usize, 10, 25];

    let far_in_first = ExtractedVirtualRange::from(VirtualRangePlan {
        layout: &layout,
        scroll_top: 240.0,
        viewport_height: 120.0,
        sticky_indices: &sticky,
        pinned_indices: &[],
    });
    assert_eq!(far_in_first.active_sticky, Some(0));
    assert!(far_in_first.range.start > 0);
    assert_eq!(far_in_first.indices[0], 0);
    assert_eq!(far_in_first.sticky_push_offset, 0.0);

    let approaching_second = ExtractedVirtualRange::from(VirtualRangePlan {
        layout: &layout,
        scroll_top: 380.0,
        viewport_height: 120.0,
        sticky_indices: &sticky,
        pinned_indices: &[],
    });
    assert_eq!(approaching_second.active_sticky, Some(0));
    assert_eq!(approaching_second.sticky_push_offset, -20.0);

    let in_second = ExtractedVirtualRange::from(VirtualRangePlan {
        layout: &layout,
        scroll_top: 400.0,
        viewport_height: 120.0,
        sticky_indices: &sticky,
        pinned_indices: &[],
    });
    assert_eq!(in_second.active_sticky, Some(10));
    assert_eq!(in_second.sticky_push_offset, 0.0);
}

#[test]
fn focus_pinning_keeps_indices_mounted_outside_overscan_and_deduplicates() {
    let layout = VirtualLayout::from((100, 30.0, 1));
    let (extracted, rows): (ExtractedVirtualRange, Vec<VirtualListRow>) = VirtualRangePlan {
        layout: &layout,
        scroll_top: 900.0,
        viewport_height: 120.0,
        sticky_indices: &[0, 20],
        pinned_indices: &[2, 95, 31, 999],
    }
    .into();

    assert_eq!(extracted.active_sticky, Some(20));
    assert!(extracted.indices.contains(&2));
    assert!(extracted.indices.contains(&20));
    assert!(extracted.indices.contains(&95));
    assert!(!extracted.indices.contains(&999));
    assert!(extracted.indices.windows(2).all(|w| w[0] < w[1]));

    let pinned_row = rows.iter().find(|row| row.index == 2).unwrap();
    assert!(pinned_row.is_pinned);
    assert!(!pinned_row.is_sticky);
    assert_eq!(pinned_row.offset_top, 60.0);

    let sticky_row = rows.iter().find(|row| row.index == 20).unwrap();
    assert!(sticky_row.is_sticky);
}

#[test]
fn empty_layout_returns_zero_range_and_zero_scroll_offset() {
    let layout = VirtualLayout::from((0, 40.0, 3));
    assert_eq!(
        VirtualRange::from((&layout, 50.0, 200.0)),
        VirtualRange::default()
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 0,
                current_scroll_top: 50.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Center,
            },
            &layout,
        ))
        .0,
        0.0
    );
}

#[test]
fn scroll_offset_respects_all_alignments_including_auto_and_clamps() {
    let layout = VirtualLayout::from((20, 50.0, 2));
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Start,
            },
            &layout,
        ))
        .0,
        200.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Center,
            },
            &layout,
        ))
        .0,
        125.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::End,
            },
            &layout,
        ))
        .0,
        50.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 4,
                current_scroll_top: 150.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Auto,
            },
            &layout,
        ))
        .0,
        150.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 10,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Auto,
            },
            &layout,
        ))
        .0,
        350.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 1,
                current_scroll_top: 300.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Nearest,
            },
            &layout,
        ))
        .0,
        50.0
    );
    assert_eq!(
        VirtualScrollOffset::from((
            VirtualScrollTarget {
                index: 19,
                current_scroll_top: 0.0,
                viewport_height: 200.0,
                align: VirtualScrollAlign::Start,
            },
            &layout,
        ))
        .0,
        800.0
    );
}

#[test]
fn grid_virtualizer_computes_2d_ranges_cells_scroll_targets_and_resizes() {
    let mut grid = GridVirtualizer {
        rows: VirtualLayout::from((100, 40.0, 1)),
        cols: VirtualLayout::from((50, 120.0, 1)),
    };
    let range = GridVirtualRange {
        rows: VirtualRange::from((&grid.rows, 400.0, 200.0)),
        cols: VirtualRange::from((&grid.cols, 600.0, 360.0)),
    };
    assert_eq!(range.rows.start, 9);
    assert_eq!(range.rows.end, 16);
    assert_eq!(range.cols.start, 4);
    assert_eq!(range.cols.end, 9);

    let top = VirtualScrollOffset::from((
        VirtualScrollTarget {
            index: 20,
            current_scroll_top: 0.0,
            viewport_height: 200.0,
            align: VirtualScrollAlign::Start,
        },
        &grid.rows,
    ))
    .0;
    let left = VirtualScrollOffset::from((
        VirtualScrollTarget {
            index: 10,
            current_scroll_top: 0.0,
            viewport_height: 360.0,
            align: VirtualScrollAlign::Start,
        },
        &grid.cols,
    ))
    .0;
    assert_eq!(top, 800.0);
    assert_eq!(left, 1200.0);

    assert_eq!(
        VirtualScrollDelta::from((&mut grid.rows, 2, 80.0, 400.0)).0,
        40.0
    );
    assert_eq!(
        VirtualScrollDelta::from((&mut grid.cols, 1, 200.0, 600.0)).0,
        80.0
    );
}

#[test]
fn scroll_preload_enforces_threshold_and_has_more_and_loading_guards() {
    let preload = ScrollPreload {
        viewports: 2,
        minimum: 200,
    };
    assert_eq!(PreloadThreshold::from((preload, 150.0)).0, 300.0);
    assert_eq!(PreloadThreshold::from((preload, 50.0)).0, 200.0);

    assert!(PreloadDecision::from((preload, 1700.0, 200.0, 2200.0, true, false)).0);
    assert!(!PreloadDecision::from((preload, 500.0, 200.0, 2200.0, true, false)).0);
    assert!(!PreloadDecision::from((preload, 1700.0, 200.0, 2200.0, false, false)).0);
    assert!(!PreloadDecision::from((preload, 1700.0, 200.0, 2200.0, true, true)).0);

    assert!(PreloadDecision::from((preload, 150.0, 100.0, true, false)).0);
    assert!(!PreloadDecision::from((preload, 400.0, 100.0, true, false)).0);
    assert!(!PreloadDecision::from((preload, 50.0, 100.0, false, false)).0);
    assert!(!PreloadDecision::from((preload, 50.0, 100.0, true, true)).0);
}

#[component]
fn VirtualListAriaProbe() -> Element {
    rsx! {
        VirtualList {
            item_count: 50,
            item_height: 30.0,
            viewport_height: 90.0,
            overscan: 1,
            sticky_indices: vec![0, 20],
            pinned_indices: vec![42],
            loading_more: true,
            skeleton_tail_count: 2,
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            render_row: move |row: VirtualListRow| rsx! {
                span { "row-{row.index}" }
            },
        }
    }
}

#[test]
fn virtual_list_renders_aria_pinned_sticky_and_skeleton_tail_without_loading_text() {
    let mut dom = VirtualDom::new(VirtualListAriaProbe);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    assert!(html.contains("aria-setsize=\"50\""), "{html}");
    assert!(html.contains("aria-posinset=\"1\""), "{html}");
    assert!(html.contains("aria-posinset=\"43\""), "{html}");
    assert!(html.contains("data-vmux-virtual-sticky=\"true\""), "{html}");
    assert!(html.contains("data-vmux-virtual-pinned=\"true\""), "{html}");
    assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
    assert!(!html.contains("Loading"), "{html}");
}
