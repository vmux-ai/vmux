use super::outline::{TitleButton, TitleGlyph};
use super::rows::TreeFocus;
use std::path::Path;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownOption, DropdownPopup};

use dioxus::prelude::*;
use vmux_ecs::event::*;
use vmux_ui::components::manager::ManagerSearch;
use vmux_ui::components::tree_row::{
    FILE_TREE_LIST_GROUP, FILE_TREE_ROW_BASE, FILE_TREE_STICKY_SURFACE, TreeRowAccent,
};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::use_ime_guard;

use super::files::Chevron;
use super::{SEARCH_INPUT_ID, SidebarView};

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

impl SearchSummary {
    pub(super) fn text(&self) -> String {
        let id = match self.floor {
            true => "editor-search-summary-capped",
            false => "editor-search-summary",
        };
        translate_with(
            id,
            &[
                ("results", TranslationValue::Number(self.total as i64)),
                ("files", TranslationValue::Number(self.files as i64)),
            ],
        )
    }

    pub(super) fn file_name(path: &str) -> String {
        Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string())
    }

    pub(super) fn relative_parent(root: &str, path: &str) -> String {
        let relative = Path::new(path)
            .strip_prefix(root)
            .unwrap_or(Path::new(path));
        let Some(parent) = relative.parent() else {
            return String::new();
        };
        parent.to_string_lossy().into_owned()
    }

    pub(super) fn count_for_file(file: &ExplorerSearchFile) -> String {
        let shown = file.matches.len();
        match file.capped {
            true => format!("{shown}+"),
            false => format!("{shown}"),
        }
    }
}

pub(super) struct PreviewSpan {
    pub(super) before: String,
    pub(super) hit: String,
    pub(super) after: String,
}

impl PreviewSpan {
    pub(super) fn split(preview: &str, col: u32, end_col: u32) -> Self {
        let start = Self::char_at(preview, col);
        let end = Self::char_at(preview, end_col).max(start);
        let mut before = String::new();
        let mut hit = String::new();
        let mut after = String::new();
        for (index, character) in preview.chars().enumerate() {
            if index < start {
                before.push(character);
            } else if index < end {
                hit.push(character);
            } else {
                after.push(character);
            }
        }
        Self { before, hit, after }
    }

    pub(super) fn char_at(preview: &str, utf16: u32) -> usize {
        let mut seen = 0u32;
        for (index, character) in preview.chars().enumerate() {
            if seen >= utf16 {
                return index;
            }
            seen += character.len_utf16() as u32;
        }
        preview.chars().count()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SearchState {
    pub(super) results: ReadSignal<Option<ExplorerSearchEvent>>,
}

impl SearchState {
    pub(super) fn run(self) {
        let results = self.results.read();
        let Some(results) = results.as_ref() else {
            return;
        };
        if results.query.trim().is_empty() {
            self.clear();
            return;
        }
        let _ = send(&ExplorerSearchRequest {
            query: results.query.clone(),
            regex: results.regex,
            case_sensitive: results.case_sensitive,
            whole_word: results.whole_word,
        });
    }

    pub(super) fn draft(self, query: String, regex: bool, case_sensitive: bool, whole_word: bool) {
        let _ = send(&ExplorerSearchDraftRequest {
            query,
            regex,
            case_sensitive,
            whole_word,
        });
    }

    pub(super) fn clear(self) {
        let _ = send(&ExplorerSearchClear);
    }

    pub(super) fn close(self) {
        self.clear();
        let _ = send(&ExplorerPanelViewSet { search: false });
    }

    pub(super) fn is_collapsed(self, path: &str) -> bool {
        self.results
            .read()
            .as_ref()
            .is_some_and(|results| results.collapsed.iter().any(|entry| entry == path))
    }

    pub(super) fn toggle_group(self, path: &str) {
        let _ = send(&ExplorerSearchGroupToggle {
            path: path.to_string(),
        });
    }

    pub(super) fn collapse_all(self) {
        let _ = send(&ExplorerSearchCollapseAll);
    }

    pub(super) fn open(self, path: &str, hit: &ExplorerSearchMatch) {
        let _ = send(&ExplorerSearchOpen {
            path: path.to_string(),
            line: hit.line,
            col: hit.col,
            end_col: hit.end_col,
        });
    }

    pub(super) fn keys(self) -> Vec<String> {
        let mut keys = Vec::new();
        let results = self.results.read();
        let Some(results) = results.as_ref() else {
            return keys;
        };
        for file in &results.files {
            if results.collapsed.iter().any(|path| path == &file.path) {
                continue;
            }
            for hit in &file.matches {
                keys.push(hit.key(&file.path));
            }
        }
        keys
    }
}

#[component]
pub(super) fn SearchView(view: ReadSignal<SidebarView>, search: SearchState) -> Element {
    let hit_focus = TreeFocus {
        key: use_signal(String::new),
    };

    let active = view().is_search();
    let focused = hit_focus.key.cloned();
    let current = search.results.read().as_ref().cloned().unwrap_or_default();
    let query = current.query.clone();
    let mut summary = None;
    let mut root = String::new();
    let mut files = Vec::new();
    let mut opened = String::new();
    if !current.query.is_empty() && !current.files.is_empty() {
        summary = Some(SearchSummary::from(&current).text());
        root = current.root.clone();
        files = current.files.clone();
        opened.clone_from(&current.opened);
    }

    rsx! {
        div { class: if active { "contents" } else { "hidden" },
            div { class: "flex h-9 shrink-0 items-center gap-1.5 pl-2 pr-2 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground",
                span { class: "truncate", {SidebarView::Search.title()} }
                div {
                    class: "pointer-events-none ml-auto flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity duration-100 focus-within:pointer-events-auto focus-within:opacity-100 group-hover/panel:pointer-events-auto group-hover/panel:opacity-100",
                    TitleButton {
                        glyph: TitleGlyph::Refresh,
                        label: translate("common-refresh"),
                        on_press: move |_| search.run(),
                    }
                    TitleButton {
                        glyph: TitleGlyph::Clear,
                        label: translate("editor-search-clear"),
                        on_press: move |_| search.close(),
                    }
                    TitleButton {
                        glyph: TitleGlyph::CollapseAll,
                        label: translate("common-collapse-all"),
                        on_press: move |_| search.collapse_all(),
                    }
                }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto pb-4",
                if let Some(summary) = summary {
                    div { class: "px-3 py-1 text-[10px] text-muted-foreground", "{summary}" }
                    div { class: "{FILE_TREE_LIST_GROUP}",
                        for file in files {
                            SearchFileGroup {
                                key: "{file.path}",
                                file,
                                root: root.clone(),
                                search,
                                hit_focus,
                                opened: opened.clone(),
                                focused: focused.clone(),
                            }
                        }
                    }
                } else if !query.is_empty() {
                    div { class: "flex h-6 items-center px-3 text-foreground/45",
                        {translate("editor-search-idle")}
                    }
                }
            }
        }
    }
}

#[component]
fn SearchFileGroup(
    file: ExplorerSearchFile,
    root: String,
    search: SearchState,
    hit_focus: TreeFocus,
    opened: String,
    focused: String,
) -> Element {
    let collapsed = search.is_collapsed(&file.path);
    let path_toggle = file.path.clone();
    let directory = SearchSummary::relative_parent(&root, &file.path);
    let body = if collapsed {
        "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-150 ease-out"
    } else {
        "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-150 ease-out"
    };
    rsx! {
        div {
            div {
                class: "{FILE_TREE_STICKY_SURFACE} sticky top-0 z-[11] flex h-[22px] cursor-default items-center gap-1 px-1 text-foreground/85 transition-colors duration-100 hover:bg-foreground/[0.08]",
                title: "{file.path}",
                onclick: move |_| search.toggle_group(&path_toggle),
                Chevron { expanded: !collapsed, loading: false }
                {rsx! { TypeIcon { path: file.path.clone(), is_dir: false, class: "h-4 w-4 shrink-0 opacity-80" } }}
                span { class: "shrink-0 truncate", {SearchSummary::file_name(&file.path)} }
                if !directory.is_empty() {
                    span { class: "min-w-0 truncate text-[10px] text-muted-foreground", "{directory}" }
                }
                span {
                    class: "ml-auto shrink-0 rounded-full bg-foreground/[0.12] px-1.5 text-[10px] tabular-nums text-muted-foreground",
                    {SearchSummary::count_for_file(&file)}
                }
            }
            div { class: "{body}",
                div { class: "min-h-0 overflow-hidden",
                    for hit in file.matches.clone() {
                        SearchHitRow {
                            key: "{hit.key(&file.path)}",
                            path: file.path.clone(),
                            hit,
                            search,
                            hit_focus,
                            opened: opened.clone(),
                            focused: focused.clone(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SearchHitRow(
    path: String,
    hit: ExplorerSearchMatch,
    search: SearchState,
    hit_focus: TreeFocus,
    opened: String,
    focused: String,
) -> Element {
    let key = hit.key(&path);
    let accent = TreeRowAccent::resolve(key == opened, key == focused);
    let span = PreviewSpan::split(&hit.preview, hit.col, hit.end_col);
    let key_click = key.clone();
    let path_click = path.clone();
    let hit_click = hit.clone();
    let path_key = path.clone();
    let hit_key = hit.clone();
    rsx! {
        div {
            id: "{TreeFocus::row_id(&key)}",
            tabindex: "-1",
            class: "{FILE_TREE_ROW_BASE} {accent.classes()} pl-6",
            title: "{path}:{hit.line}",
            onkeydown: move |event: Event<KeyboardData>| {
                let forward = match event.key() {
                    Key::ArrowDown => true,
                    Key::ArrowUp => false,
                    Key::Enter => {
                        event.prevent_default();
                        event.stop_propagation();
                        search.open(&path_key, &hit_key);
                        return;
                    }
                    _ => return,
                };
                event.prevent_default();
                event.stop_propagation();
                hit_focus.step(&search.keys(), forward);
            },
            onclick: move |_| {
                hit_focus.at(key_click.clone());
                search.open(&path_click, &hit_click);
            },
            span { class: "w-full truncate font-mono text-[10px]",
                span { class: "text-muted-foreground", "{span.before}" }
                span { class: "rounded-sm bg-primary/30 text-foreground", "{span.hit}" }
                span { class: "text-muted-foreground", "{span.after}" }
            }
        }
    }
}

#[component]
pub(super) fn SearchInput(search: SearchState, view: ReadSignal<SidebarView>) -> Element {
    let ime = use_ime_guard();
    let (query, regex, case_sensitive, whole_word) = {
        let results = search.results.read();
        match results.as_ref() {
            Some(results) => (
                results.query.clone(),
                results.regex,
                results.case_sensitive,
                results.whole_word,
            ),
            None => (String::new(), false, false, false),
        }
    };
    rsx! {
        div {
            class: "contents",
            oncompositionstart: move |_| ime.start(),
            oncompositionend: move |_| ime.commit(),
            vmux_ui::components::manager::ManagerSearchRow { ManagerSearch {
                id: Some(SEARCH_INPUT_ID.to_string()),
                value: query,
                placeholder: translate("editor-find-in-files-placeholder"),
                onsearch: move |query: String| {
                    let searching = !query.trim().is_empty();
                    search.draft(query, regex, case_sensitive, whole_word);
                    if searching != view().is_search() {
                        let _ = send(&ExplorerPanelViewSet { search: searching });
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    if ime.swallows(&event) {
                        return;
                    }
                    match event.key() {
                        Key::Enter => {
                            event.prevent_default();
                            search.run();
                        }
                        Key::Escape => {
                            event.prevent_default();
                            search.close();
                        }
                        _ => {}
                    }
                },
                suffix: rsx! { SearchOptions { search } },
            } }
        }
    }
}

#[component]
fn SearchOptions(search: SearchState) -> Element {
    let mut open = use_signal(|| false);
    let (query, regex, case_sensitive, whole_word) = {
        let results = search.results.read();
        match results.as_ref() {
            Some(results) => (
                results.query.clone(),
                results.regex,
                results.case_sensitive,
                results.whole_word,
            ),
            None => (String::new(), false, false, false),
        }
    };
    let case_query = query.clone();
    let whole_query = query.clone();
    let active = regex || case_sensitive || whole_word;
    rsx! {
        Dropdown {
            open: open(),
            keyboard_navigation: true,
            on_dismiss: move |_| open.set(false),
            Button {
                aria_label: translate("common-filter"),
                aria_haspopup: "menu",
                aria_expanded: open(),
                "data-vmux-dropdown-trigger": "true",
                size: ButtonSize::Icon,
                variant: ButtonVariant::Ghost,
                class: if active { "size-5 text-primary" } else { "size-5" },
                onmousedown: move |event: MouseEvent| event.prevent_default(),
                onclick: move |_| open.set(!open()),
                LineIconView { icon: LineIcon::Ellipsis, class: "size-3.5" }
            }
            if open() {
                DropdownPopup { align: DropdownAlign::End, class: "min-w-44 p-1",
                    DropdownOption {
                        label: translate("editor-find-case"), selected: case_sensitive,
                        onclick: move |_| search.draft(case_query.clone(), regex, !case_sensitive, whole_word),
                        trailing: rsx! { if case_sensitive { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                    DropdownOption {
                        label: translate("editor-find-whole-word"), selected: whole_word,
                        onclick: move |_| search.draft(whole_query.clone(), regex, case_sensitive, !whole_word),
                        trailing: rsx! { if whole_word { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                    DropdownOption {
                        label: translate("editor-find-regex"), selected: regex,
                        onclick: move |_| search.draft(query.clone(), !regex, case_sensitive, whole_word),
                        trailing: rsx! { if regex { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                }
            }
        }
    }
}
