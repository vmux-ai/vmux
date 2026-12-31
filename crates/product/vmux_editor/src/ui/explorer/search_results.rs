use std::fmt;
use std::path::Path;

use dioxus::prelude::*;
use vmux_contract::event::*;
use vmux_ui::components::tree_row::{FILE_TREE_ROW_BASE, FILE_TREE_STICKY_SURFACE, TreeRowAccent};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate_with};
use vmux_ui::transport::HostEffect;

use super::files::Chevron;
use super::rows::{ExplorerRowId, TreeFocus};
use super::search::SearchState;

const SEARCH_ROW_HEIGHT: f64 = 22.0;
const SEARCH_OVERSCAN: usize = 6;

#[derive(PartialEq, Eq, Debug)]
pub(super) struct SearchSummary {
    pub(super) total: usize,
    pub(super) files: usize,
    pub(super) floor: bool,
}

impl From<&ExplorerSearchEvent> for SearchSummary {
    fn from(results: &ExplorerSearchEvent) -> Self {
        let mut total = 0usize;
        let mut floor = results.capped;
        for file in &results.files {
            total += file.matches.len();
            if file.capped {
                floor = true;
            }
        }
        Self {
            total,
            files: results.files.len(),
            floor,
        }
    }
}

impl fmt::Display for SearchSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = match self.floor {
            true => "editor-search-summary-capped",
            false => "editor-search-summary",
        };
        let text = translate_with(
            id,
            &[
                ("results", TranslationValue::Number(self.total as i64)),
                ("files", TranslationValue::Number(self.files as i64)),
            ],
        );
        f.write_str(&text)
    }
}

#[cfg(test)]
impl SearchSummary {
    pub(super) fn relative_parent(root: &str, path: &str) -> String {
        let relative = Path::new(path)
            .strip_prefix(root)
            .unwrap_or(Path::new(path));
        let Some(parent) = relative.parent() else {
            return String::new();
        };
        parent.to_string_lossy().into_owned()
    }
}

pub(super) struct PreviewSpan {
    pub(super) before: String,
    pub(super) hit: String,
    pub(super) after: String,
}

impl From<(&str, u32, u32)> for PreviewSpan {
    fn from((preview, col, end_col): (&str, u32, u32)) -> Self {
        let mut seen = 0u32;
        let mut before = String::new();
        let mut hit = String::new();
        let mut after = String::new();
        let end_utf16 = end_col.max(col);
        for character in preview.chars() {
            if seen < col {
                before.push(character);
            } else if seen < end_utf16 {
                hit.push(character);
            } else {
                after.push(character);
            }
            seen += character.len_utf16() as u32;
        }
        Self { before, hit, after }
    }
}

#[cfg(test)]
impl PreviewSpan {
    pub(super) fn split(preview: &str, col: u32, end_col: u32) -> Self {
        Self::from((preview, col, end_col))
    }
}

#[derive(Clone, PartialEq, Eq)]
struct SearchFileHeaderRow {
    file: ExplorerSearchFile,
    collapsed: bool,
    directory: String,
}

#[derive(Clone, PartialEq, Eq)]
struct SearchHitItemRow {
    path: String,
    hit: ExplorerSearchMatch,
}

#[derive(Clone, PartialEq, Eq)]
struct SearchListRow {
    header: Option<SearchFileHeaderRow>,
    hit: Option<SearchHitItemRow>,
}

struct SearchVirtualPlan {
    rows: Vec<SearchListRow>,
    sticky_indices: Vec<usize>,
    pinned_indices: Vec<usize>,
    focus_index: Option<usize>,
    hit_keys: Vec<String>,
}

impl From<(&ExplorerSearchEvent, &str)> for SearchVirtualPlan {
    fn from((results, focused): (&ExplorerSearchEvent, &str)) -> Self {
        let mut rows = Vec::new();
        let mut sticky_indices = Vec::new();
        let mut pinned_indices = Vec::new();
        let mut focus_index = None;
        let mut hit_keys = Vec::new();
        for file in &results.files {
            let collapsed = results.collapsed.iter().any(|entry| entry == &file.path);
            let relative = Path::new(&file.path)
                .strip_prefix(&results.root)
                .unwrap_or(Path::new(&file.path));
            let directory = relative
                .parent()
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_default();
            let header_index = rows.len();
            sticky_indices.push(header_index);
            rows.push(SearchListRow {
                header: Some(SearchFileHeaderRow {
                    file: file.clone(),
                    collapsed,
                    directory,
                }),
                hit: None,
            });
            if collapsed {
                continue;
            }
            for hit in &file.matches {
                let row_index = rows.len();
                let key = format!("{}:{}:{}", file.path, hit.line, hit.col);
                if key == focused {
                    focus_index = Some(row_index);
                    if !pinned_indices.contains(&row_index) {
                        pinned_indices.push(row_index);
                    }
                }
                if key == results.opened && !pinned_indices.contains(&row_index) {
                    pinned_indices.push(row_index);
                }
                hit_keys.push(key);
                rows.push(SearchListRow {
                    header: None,
                    hit: Some(SearchHitItemRow {
                        path: file.path.clone(),
                        hit: hit.clone(),
                    }),
                });
            }
        }
        Self {
            rows,
            sticky_indices,
            pinned_indices,
            focus_index,
            hit_keys,
        }
    }
}

#[component]
pub(super) fn SearchResultsVirtualList(
    results: ExplorerSearchEvent,
    has_more: bool,
    loading_more: bool,
    viewport_height: f64,
    search: SearchState,
    hit_focus: TreeFocus,
    on_load_more: EventHandler<()>,
) -> Element {
    let _ = search;
    let focused = hit_focus.key.cloned();
    let opened = results.opened.clone();
    let plan = SearchVirtualPlan::from((&results, focused.as_str()));
    let rows = plan.rows;
    let item_count = rows.len();
    let hit_keys = plan.hit_keys;

    rsx! {
        VirtualList {
            id: "explorer-search-results".to_string(),
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            class: "min-h-0 flex-1 max-h-none! pb-4".to_string(),
            item_count,
            item_height: SEARCH_ROW_HEIGHT,
            viewport_height,
            overscan: SEARCH_OVERSCAN,
            sticky_indices: plan.sticky_indices,
            pinned_indices: plan.pinned_indices,
            scroll_to_index: plan.focus_index,
            scroll_align: VirtualScrollAlign::Nearest,
            has_more,
            loading_more,
            skeleton_tail_count: 3,
            on_load_more,
            render_row: move |vrow: VirtualListRow| {
                let Some(row) = rows.get(vrow.index) else {
                    return rsx! {};
                };
                if let Some(header) = &row.header {
                    return rsx! {
                        SearchFileHeader {
                            header: header.clone(),
                        }
                    };
                }
                if let Some(hit_row) = &row.hit {
                    return rsx! {
                        SearchHitRow {
                            path: hit_row.path.clone(),
                            hit: hit_row.hit.clone(),
                            hit_focus,
                            hit_keys: hit_keys.clone(),
                            opened: opened.clone(),
                            focused: focused.clone(),
                        }
                    };
                }
                rsx! {}
            },
        }
    }
}

#[component]
fn SearchFileHeader(header: SearchFileHeaderRow) -> Element {
    let path_toggle = header.file.path.clone();
    let file_name = Path::new(&header.file.path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| header.file.path.clone());
    let shown = header.file.matches.len();
    let count = match header.file.capped {
        true => format!("{shown}+"),
        false => format!("{shown}"),
    };
    rsx! {
        div {
            class: "{FILE_TREE_STICKY_SURFACE} flex h-[22px] cursor-default items-center gap-1 px-1 text-foreground/85 transition-colors duration-100 hover:bg-foreground/[0.08]",
            title: "{header.file.path}",
            onclick: move |_| {
                let _ = send(&ExplorerSearchGroupToggle {
                    path: path_toggle.clone(),
                });
            },
            Chevron { expanded: !header.collapsed, loading: false }
            {rsx! { TypeIcon { path: header.file.path.clone(), is_dir: false, class: "h-4 w-4 shrink-0 opacity-80" } }}
            span { class: "shrink-0 truncate", "{file_name}" }
            if !header.directory.is_empty() {
                span { class: "min-w-0 truncate text-[10px] text-muted-foreground", "{header.directory}" }
            }
            span {
                class: "ml-auto shrink-0 rounded-full bg-foreground/[0.12] px-1.5 text-[10px] tabular-nums text-muted-foreground",
                "{count}"
            }
        }
    }
}

#[component]
fn SearchHitRow(
    path: String,
    hit: ExplorerSearchMatch,
    mut hit_focus: TreeFocus,
    hit_keys: Vec<String>,
    opened: String,
    focused: String,
) -> Element {
    let key = format!("{}:{}:{}", path, hit.line, hit.col);
    let accent = <&str>::from(TreeRowAccent::from((key == opened, key == focused)));
    let span = PreviewSpan::from((hit.preview.as_str(), hit.col, hit.end_col));
    let key_click = key.clone();
    let path_click = path.clone();
    let hit_click = hit.clone();
    let path_key = path.clone();
    let hit_key = hit.clone();
    rsx! {
        div {
            id: "{ExplorerRowId::from(key.as_str()).0}",
            tabindex: "-1",
            class: "{FILE_TREE_ROW_BASE} {accent} pl-6",
            title: "{path}:{hit.line}",
            onkeydown: move |event: Event<KeyboardData>| {
                let forward = match event.key() {
                    Key::ArrowDown => true,
                    Key::ArrowUp => false,
                    Key::Enter => {
                        event.prevent_default();
                        event.stop_propagation();
                        let _ = send(&ExplorerSearchOpen {
                            path: path_key.clone(),
                            line: hit_key.line,
                            col: hit_key.col,
                            end_col: hit_key.end_col,
                        });
                        return;
                    }
                    _ => return,
                };
                event.prevent_default();
                event.stop_propagation();
                if !hit_keys.is_empty() {
                    let current = hit_focus.key.peek().clone();
                    let at = hit_keys.iter().position(|k| *k == current);
                    let next = match (at, forward) {
                        (Some(index), true) => (index + 1).min(hit_keys.len() - 1),
                        (Some(index), false) => index.saturating_sub(1),
                        (None, true) => 0,
                        (None, false) => hit_keys.len() - 1,
                    };
                    let next_key = hit_keys[next].clone();
                    let id = ExplorerRowId::from(next_key.as_str()).0;
                    hit_focus.key.set(next_key);
                    let _ = bool::from(HostEffect::ScrollIntoView {
                        element: id.clone(),
                    });
                    () = <()>::from(FocusClaim::from(id));
                }
            },
            onclick: move |_| {
                hit_focus.key.set(key_click.clone());
                let _ = send(&ExplorerSearchOpen {
                    path: path_click.clone(),
                    line: hit_click.line,
                    col: hit_click.col,
                    end_col: hit_click.end_col,
                });
            },
            span { class: "w-full truncate font-mono text-[10px]",
                span { class: "text-muted-foreground", "{span.before}" }
                span { class: "rounded-sm bg-primary/30 text-foreground", "{span.hit}" }
                span { class: "text-muted-foreground", "{span.after}" }
            }
        }
    }
}
