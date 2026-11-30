#![allow(non_snake_case)]

use search::SearchInput;
use std::rc::Rc;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate_with};

use dioxus::prelude::*;
use vmux_ecs::event::*;
use vmux_ui::components::skeleton::Skeleton;
use vmux_ui::i18n::translate;

use super::state::FileUi;
use files::ExplorerFilesSection;
use outline::{ExplorerContextMenu, ExplorerOutlineSection, ExplorerPromptDialog};
use rows::{StickySection, TreeFocus, TreeRows};
#[cfg(test)]
use search::{PreviewSpan, SearchSummary};
use search::{SearchState, SearchView};

mod files;
mod outline;
mod rows;
mod search;

pub const SEARCH_INPUT_ID: &str = "explorer-search-input";

#[component]
pub fn ExplorerPanel(
    visible: Memo<bool>,
    caret_line: u32,
    view: ReadSignal<SidebarView>,
) -> Element {
    let notice =
        FileUi::current().use_value(|state: &FileUiState| Some(&state.explorer.explorer_notice));
    let panel = FileUi::current().use_value(|state| state.explorer.explorer_panel.as_ref());
    let prompt = FileUi::current().use_value(|state| Some(&state.explorer.explorer_prompt));
    let results = FileUi::current().use_value(|state| Some(&state.explorer.explorer_search));
    let search = SearchState {
        results: results.into(),
    };
    let rows = use_signal(Vec::<MotionRow>::new);
    let tree = TreeRows {
        rows,
        generation: use_signal(|| 0u32),
    };
    let focus_generation = use_signal(|| 0u32);
    let mut focus_revision = use_signal(|| 0u64);
    let scroller = use_signal(|| None::<Rc<MountedData>>);
    let files_sticky = StickySection::new(scroller);
    let outline_sticky = StickySection::new(scroller);
    let tree_focus = TreeFocus {
        key: use_signal(String::new),
    };
    let outline_focus = TreeFocus {
        key: use_signal(String::new),
    };
    let show_files = panel.read().as_ref().is_none_or(|panel| panel.files);
    let show_outline = panel.read().as_ref().is_none_or(|panel| panel.outline);
    let menu = use_signal(|| None::<TreeMenu>);

    use_effect(move || {
        if !visible() {
            TreeFocus::cancel(focus_generation);
        }
    });

    let tree_event = FileUi::current().use_field(|state| state.explorer.explorer_tree.as_ref());
    use_effect(move || {
        tree_event.for_each(|e| tree.reconcile(e.rows));
    });
    let focus_event = FileUi::current().use_field(|state| state.explorer.explorer_focus.as_ref());
    use_effect(move || {
        focus_event.for_each(|e| {
            if e.revision <= *focus_revision.peek() {
                return;
            }
            focus_revision.set(e.revision);
            if visible() {
                tree_focus.at(e.path.clone());
                TreeFocus::schedule(e.path, focus_generation, e.reveal);
            }
        });
    });

    rsx! {
        div { class: "group/panel relative flex h-full w-full flex-col overflow-hidden bg-background font-sans text-xs text-foreground select-none",
            SearchInput { search, view }
            SearchView { view, search }
            div {
                class: if view().is_search() {
                    "hidden"
                } else {
                    "group/tree min-h-0 flex-1 overflow-y-auto pb-4"
                },
                onmounted: move |event: Event<MountedData>| {
                    let mut handle = scroller;
                    handle.set(Some(event.data()));
                    files_sticky.measure();
                    outline_sticky.measure();
                },
                onscroll: move |_| {
                    files_sticky.measure();
                    outline_sticky.measure();
                },
                ExplorerFilesSection {
                    visible,
                    view,
                    show_files,
                    tree,
                    tree_focus,
                    files_sticky,
                    menu,
                }
                ExplorerOutlineSection {
                    visible,
                    view,
                    caret_line,
                    show_outline,
                    outline_focus,
                    outline_sticky,
                }
            }
            if let Some(current) = menu() {
                ExplorerContextMenu { current, menu }
            }
            if let Some(current) = prompt().filter(|prompt| prompt.open) {
                ExplorerPromptDialog { current }
            }
            if let Some(current) = notice() {
                ExplorerNoticeBanner { notice: current }
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SidebarView {
    #[default]
    Explorer,
    Search,
}

impl SidebarView {
    fn is_search(self) -> bool {
        self == Self::Search
    }

    fn title(self) -> String {
        match self {
            Self::Explorer => translate("editor-explorer"),
            Self::Search => translate("editor-search"),
        }
    }
}

#[derive(Clone, PartialEq)]
struct MotionRow {
    row: TreeRow,
    visible: bool,
}

#[derive(Clone, PartialEq)]
struct TreeMenu {
    path: String,
    name: String,
    is_dir: bool,
    is_root: bool,
    x: f64,
    y: f64,
}

#[component]
fn ExplorerNoticeBanner(notice: ExplorerNotice) -> Element {
    let Some(message) = notice.message else {
        return rsx! {};
    };
    let mut text = message.clone();
    if notice.ok {
        for (prefix, id) in [
            ("Created folder ", "editor-created-folder"),
            ("Created file ", "editor-created-file"),
            ("Renamed to ", "editor-renamed-to"),
            ("Deleted ", "editor-deleted"),
        ] {
            if let Some(name) = message.strip_prefix(prefix) {
                text = translate_with(id, &[("name", TranslationValue::String(name))]);
                break;
            }
        }
    }
    rsx! {
        button {
            class: if notice.ok {
                "absolute bottom-3 left-3 right-3 z-[997] animate-[dx-fade-zoom-in_150ms_ease-out_forwards] rounded-lg bg-success/90 px-3 py-2 text-left text-xs text-white shadow-lg"
            } else {
                "absolute bottom-3 left-3 right-3 z-[997] animate-[dx-fade-zoom-in_150ms_ease-out_forwards] rounded-lg bg-red-500/90 px-3 py-2 text-left text-xs text-white shadow-lg"
            },
            onclick: move |_| {
                let _ = send(&ExplorerNoticeDismissRequest);
            },
            "{text}"
        }
    }
}

#[component]
fn ExplorerTreeSkeleton() -> Element {
    rsx! {
        div { aria_busy: true, class: "flex flex-col gap-1 px-3 py-1",
            for width in ["w-7/12", "w-10/12", "w-8/12", "w-9/12", "w-6/12"] {
                div { class: "flex h-5 items-center gap-2",
                    Skeleton { class: "size-3 shrink-0 rounded-sm bg-foreground/[0.05]" }
                    Skeleton { class: "h-3 {width} bg-foreground/[0.055]" }
                }
            }
        }
    }
}

#[component]
pub fn OutlineGlyph(kind: u8) -> Element {
    let label = match kind {
        15 => "abc",
        12 => "fn",
        5 | 23 => "{}",
        _ => "\u{25C6}",
    };
    rsx! {
        span { class: "inline-block w-6 shrink-0 text-center text-[9px] font-semibold text-primary/80", "{label}" }
    }
}

#[cfg(test)]
mod tests {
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
        assert_eq!(TreeFocus::caret_symbol(&rows, 4), "2-nested");
        assert_eq!(TreeFocus::caret_symbol(&rows, 7), "0-first");
        assert_eq!(TreeFocus::caret_symbol(&rows, 12), "");
        assert_eq!(TreeFocus::caret_symbol(&[], 3), "");
    }

    #[test]
    fn a_symbol_with_no_extent_holds_the_caret_until_the_next_one_starts() {
        let rows = [
            TestFixture::span("open", 0, OutlineRow::OPEN_END, 0),
            TestFixture::span("bounded", 4, 6, 1),
            TestFixture::span("later", 40, OutlineRow::OPEN_END, 0),
        ];
        assert_eq!(TreeFocus::caret_symbol(&rows, 5), "4-bounded");
        assert_eq!(TreeFocus::caret_symbol(&rows, 20), "0-open");
        assert_eq!(TreeFocus::caret_symbol(&rows, 900), "40-later");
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
        assert_eq!(StickySection::ancestor_chain(&depths, 4), vec![0, 1, 2]);
        assert_eq!(StickySection::ancestor_chain(&depths, 5), vec![0]);
    }

    #[test]
    fn chain_skips_siblings_and_deeper_rows_above() {
        let depths = [0, 1, 2, 2, 1, 2];
        assert_eq!(StickySection::ancestor_chain(&depths, 5), vec![0, 4]);
    }

    #[test]
    fn chain_is_empty_at_the_first_row_and_past_the_end() {
        let depths = [0, 1, 2];
        assert!(StickySection::ancestor_chain(&depths, 0).is_empty());
        assert!(StickySection::ancestor_chain(&depths, 3).is_empty());
        assert!(StickySection::ancestor_chain(&[], 0).is_empty());
    }

    #[test]
    fn chain_keeps_the_outermost_levels_within_the_cap() {
        let depths: Vec<u16> = (0..12u16).collect();
        let chain = StickySection::ancestor_chain(&depths, 11);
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
        let merged = TreeRows::merge(&current, &next);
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

        let merged = TreeRows::merge(&[], &[row("a"), row("b")]);

        assert!(merged.iter().all(|(_, visible)| !visible));
    }
}
