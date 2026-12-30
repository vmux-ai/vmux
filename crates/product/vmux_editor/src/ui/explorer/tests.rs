use super::files::ExplorerFilesVirtualTree;
use super::outline::ExplorerOutlineVirtualList;
use super::rows::{CaretSymbol, MergedTreeRows, StickyAncestors, StickySection, TreeFocus};
use super::search::SearchState;
use super::search_results::{PreviewSpan, SearchResultsVirtualList, SearchSummary};
use super::*;

struct TestFixture;

impl TestFixture {
    fn span(name: &str, line: u32, end_line: u32, depth: u16) -> OutlineRow {
        OutlineRow {
            name: name.to_string(),
            kind: 12,
            line,
            end_line,
            depth,
        }
    }

    fn hit_file(path: &str, lines: &[u32], capped: bool) -> ExplorerSearchFile {
        let mut matches = Vec::new();
        for line in lines {
            matches.push(ExplorerSearchMatch {
                line: *line,
                col: 0,
                end_col: 1,
                preview: String::new(),
            });
        }
        ExplorerSearchFile {
            path: path.to_string(),
            matches,
            capped,
        }
    }
}

#[test]
fn the_caret_marks_the_innermost_symbol_holding_it_and_nothing_above_the_first() {
    let rows = [
        TestFixture::span("first", 0, 8, 0),
        TestFixture::span("nested", 2, 6, 1),
        TestFixture::span("second", 20, 30, 0),
    ];
    assert_eq!(CaretSymbol::from((rows.as_slice(), 4)).0, "2-nested");
    assert_eq!(CaretSymbol::from((rows.as_slice(), 7)).0, "0-first");
    assert_eq!(CaretSymbol::from((rows.as_slice(), 12)).0, "");
    assert_eq!(CaretSymbol::from((&[][..], 3)).0, "");
}

#[test]
fn a_symbol_with_no_extent_holds_the_caret_until_the_next_one_starts() {
    let rows = [
        TestFixture::span("open", 0, OutlineRow::OPEN_END, 0),
        TestFixture::span("bounded", 4, 6, 1),
        TestFixture::span("later", 40, OutlineRow::OPEN_END, 0),
    ];
    assert_eq!(CaretSymbol::from((rows.as_slice(), 5)).0, "4-bounded");
    assert_eq!(CaretSymbol::from((rows.as_slice(), 20)).0, "0-open");
    assert_eq!(CaretSymbol::from((rows.as_slice(), 900)).0, "40-later");
}

#[test]
fn the_highlight_lands_on_the_match_when_the_line_holds_astral_characters() {
    let span = PreviewSpan::split("let \u{1F600} = \"needle\";", 10, 16);

    assert_eq!(span.before, "let \u{1F600} = \"");
    assert_eq!(span.hit, "needle");
    assert_eq!(span.after, "\";");
}

#[test]
fn a_match_past_the_truncated_preview_highlights_nothing_and_loses_no_text() {
    let span = PreviewSpan::split("short", 40, 46);

    assert_eq!(span.before, "short");
    assert!(span.hit.is_empty());
    assert!(span.after.is_empty());
}

#[test]
fn a_total_reads_as_a_floor_when_either_the_sweep_or_any_file_was_capped() {
    let whole = ExplorerSearchEvent {
        root: "/r".to_string(),
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
        files: vec![
            TestFixture::hit_file("/r/a.rs", &[1, 2], false),
            TestFixture::hit_file("/r/b.rs", &[7], false),
        ],
        capped: false,
        collapsed: Vec::new(),
        opened: String::new(),
    };
    assert_eq!(
        SearchSummary::from(&whole),
        SearchSummary {
            total: 3,
            files: 2,
            floor: false,
        }
    );

    let mut per_file = whole.clone();
    per_file.files[1].capped = true;
    assert!(SearchSummary::from(&per_file).floor);

    let mut swept = whole.clone();
    swept.capped = true;
    assert!(SearchSummary::from(&swept).floor);
}

#[test]
fn a_group_shows_the_folder_under_the_root_and_nothing_for_a_root_level_file() {
    assert_eq!(
        SearchSummary::relative_parent("/r", "/r/src/host/lib.rs"),
        "src/host"
    );
    assert_eq!(SearchSummary::relative_parent("/r", "/r/lib.rs"), "");
    assert_eq!(
        SearchSummary::relative_parent("/r", "/elsewhere/lib.rs"),
        "/elsewhere"
    );
}

#[test]
fn chain_is_the_enclosing_folders_outermost_first() {
    let depths = [0, 1, 2, 3, 3, 1];
    assert_eq!(
        StickyAncestors::from((depths.as_slice(), 4)).0,
        vec![0, 1, 2]
    );
    assert_eq!(StickyAncestors::from((depths.as_slice(), 5)).0, vec![0]);
}

#[test]
fn chain_skips_siblings_and_deeper_rows_above() {
    let depths = [0, 1, 2, 2, 1, 2];
    assert_eq!(StickyAncestors::from((depths.as_slice(), 5)).0, vec![0, 4]);
}

#[test]
fn chain_is_empty_at_the_first_row_and_past_the_end() {
    let depths = [0, 1, 2];
    assert!(StickyAncestors::from((depths.as_slice(), 0)).0.is_empty());
    assert!(StickyAncestors::from((depths.as_slice(), 3)).0.is_empty());
    assert!(StickyAncestors::from((&[][..], 0)).0.is_empty());
}

#[test]
fn chain_keeps_the_outermost_levels_within_the_cap() {
    let depths: Vec<u16> = (0..12u16).collect();
    let chain = StickyAncestors::from((depths.as_slice(), 11)).0;
    assert_eq!(chain.len(), StickySection::DEPTH_MAX);
    assert_eq!(chain, vec![0, 1, 2, 3, 4]);
}

#[test]
fn tree_motion_merge_is_linear_ordered_and_marks_entries() {
    let row = |path: &str| TreeRow {
        name: path.to_string(),
        path: path.to_string(),
        depth: 0,
        is_dir: false,
        expanded: false,
        loading: false,
    };
    let current = vec![row("a"), row("b"), row("c"), row("d")];
    let next = vec![row("a"), row("x"), row("d")];
    let merged = MergedTreeRows::from((current.as_slice(), next.as_slice())).0;
    assert_eq!(
        merged
            .iter()
            .map(|(row, visible)| (row.path.as_str(), *visible))
            .collect::<Vec<_>>(),
        vec![
            ("a", true),
            ("b", false),
            ("c", false),
            ("x", false),
            ("d", true)
        ]
    );
}

#[test]
fn a_tree_arriving_into_nothing_is_entirely_hidden() {
    let row = |path: &str| TreeRow {
        name: path.to_string(),
        path: path.to_string(),
        depth: 0,
        is_dir: false,
        expanded: false,
        loading: false,
    };

    let merged = MergedTreeRows::from((&[][..], &[row("a"), row("b")][..])).0;

    assert!(merged.iter().all(|(_, visible)| !visible));
}

#[component]
fn ExplorerTreeBoundedProbe() -> Element {
    let rows: Vec<MotionRow> = (0..5_000)
        .map(|index| MotionRow {
            row: TreeRow {
                name: format!("file_{index:04}.rs"),
                path: format!("/repo/src/file_{index:04}.rs"),
                depth: u16::from(index % 3 != 0),
                is_dir: index % 25 == 0,
                expanded: index % 25 == 0,
                loading: false,
            },
            visible: true,
        })
        .collect();
    let tree_focus = TreeFocus {
        key: use_signal(|| "/repo/src/file_4500.rs".to_string()),
    };
    let menu = use_signal(|| None::<TreeMenu>);
    rsx! {
        ExplorerFilesVirtualTree {
            rows,
            current_path: "/repo/src/file_4500.rs".to_string(),
            focused_path: "/repo/src/file_4500.rs".to_string(),
            viewport_height: 440.0,
            tree_focus,
            menu,
        }
    }
}

#[test]
fn explorer_tree_renders_bounded_dom_for_five_thousand_rows_and_pins_active_file() {
    let mut dom = VirtualDom::new(ExplorerTreeBoundedProbe);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let rendered = html.matches("data-vmux-virtual-index=").count();
    assert!(
        rendered > 0 && rendered < 80,
        "expected bounded virtual rows for 5,000 tree entries, got {rendered}"
    );
    assert!(html.contains("data-vmux-virtual-total=\"5000\""));
    assert!(html.contains("role=\"tree\""));
    assert!(html.contains("role=\"treeitem\""));
    assert!(html.contains("file_4500.rs"));
    assert!(html.contains("data-vmux-virtual-pinned=\"true\""));
}

#[component]
fn SearchResultsBoundedProbe() -> Element {
    let mut files = Vec::with_capacity(200);
    for file_idx in 0..200 {
        let mut matches = Vec::with_capacity(20);
        for hit_idx in 0..20 {
            matches.push(ExplorerSearchMatch {
                line: hit_idx + 1,
                col: 4,
                end_col: 10,
                preview: format!("let needle_{file_idx}_{hit_idx} = 1;"),
            });
        }
        files.push(ExplorerSearchFile {
            path: format!("/repo/src/mod_{file_idx:03}.rs"),
            matches,
            capped: false,
        });
    }
    let event = ExplorerSearchEvent {
        root: "/repo".to_string(),
        query: "needle".to_string(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
        files,
        capped: true,
        collapsed: Vec::new(),
        opened: String::new(),
    };
    let signal = use_signal(|| Some(event.clone()));
    let search = SearchState {
        results: signal.into(),
    };
    let hit_focus = TreeFocus {
        key: use_signal(String::new),
    };
    rsx! {
        SearchResultsVirtualList {
            results: event,
            has_more: true,
            loading_more: true,
            viewport_height: 440.0,
            search,
            hit_focus,
            on_load_more: move |_| {},
        }
    }
}

#[test]
fn workspace_search_renders_bounded_dom_with_sticky_headers_and_loading_skeleton() {
    let mut dom = VirtualDom::new(SearchResultsBoundedProbe);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let rendered = html.matches("data-vmux-virtual-index=").count();
    assert!(
        rendered > 0 && rendered < 80,
        "expected bounded virtual rows for 4,200 search rows, got {rendered}"
    );
    assert!(html.contains("data-vmux-virtual-total=\"4200\""));
    assert!(html.contains("data-vmux-virtual-sticky=\"true\""));
    assert!(html.contains("data-vmux-virtual-skeleton"));
}

#[component]
fn OutlineBoundedProbe() -> Element {
    let items: Vec<OutlineRow> = (0..1_200)
        .map(|index| OutlineRow {
            name: format!("symbol_{index:04}"),
            kind: 12,
            line: index * 10,
            end_line: index * 10 + 8,
            depth: u16::from(index % 4 != 0),
        })
        .collect();
    let outline_focus = TreeFocus {
        key: use_signal(String::new),
    };
    rsx! {
        ExplorerOutlineVirtualList {
            items,
            caret_line: 9_504,
            focused_symbol: String::new(),
            viewport_height: 260.0,
            outline_focus,
        }
    }
}

#[test]
fn editor_outline_renders_bounded_dom_for_over_one_thousand_symbols_and_pins_caret() {
    let mut dom = VirtualDom::new(OutlineBoundedProbe);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);

    let rendered = html.matches("data-vmux-virtual-index=").count();
    assert!(
        rendered > 0 && rendered < 80,
        "expected bounded virtual rows for 1,200 outline symbols, got {rendered}"
    );
    assert!(html.contains("data-vmux-virtual-total=\"1200\""));
    assert!(html.contains("symbol_0950"));
    assert!(html.contains("data-vmux-virtual-pinned=\"true\""));
}
