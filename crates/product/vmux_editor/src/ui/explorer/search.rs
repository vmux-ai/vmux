use super::outline::{TitleButton, TitleGlyph};
use super::rows::TreeFocus;
use super::search_results::{SearchResultsVirtualList, SearchSummary};
use crate::event::{ExplorerSearchLoadMoreRequest, ExplorerSearchPaginationUiState};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownOption, DropdownPopup};

use dioxus::prelude::*;
use vmux_contract::event::*;
use vmux_ui::components::manager::ManagerSearch;
use vmux_ui::components::tree_row::FILE_TREE_LIST_GROUP;
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

use super::{SEARCH_INPUT_ID, SidebarView};

const SEARCH_DEFAULT_VIEWPORT: f64 = 440.0;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct SearchState {
    pub(super) results: ReadSignal<Option<ExplorerSearchEvent>>,
}

#[component]
pub(super) fn SearchView(view: ReadSignal<SidebarView>, search: SearchState) -> Element {
    let hit_focus = TreeFocus {
        key: use_signal(String::new),
    };
    let pagination = use_context::<UiStateBinding<ExplorerSearchPaginationUiState>>().state;
    let active = view() == SidebarView::Search;
    let current = search.results.read().as_ref().cloned().unwrap_or_default();
    let page_state = pagination.read().clone();
    let has_more = page_state.has_more;
    let loading_more = page_state.loading_more;
    let query = current.query.clone();
    let has_results = !current.query.is_empty() && !current.files.is_empty();
    let summary = has_results.then(|| SearchSummary::from(&current).to_string());

    rsx! {
        div {
            class: if active { "flex min-h-0 flex-1 flex-col overflow-hidden" } else { "hidden" },
            div { class: "flex h-9 shrink-0 items-center gap-1.5 pl-2 pr-2 text-[11px] font-semibold uppercase tracking-wider text-muted-foreground",
                span { class: "truncate", {translate("editor-search")} }
                div {
                    class: "pointer-events-none ml-auto flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity duration-100 focus-within:pointer-events-auto focus-within:opacity-100 group-hover/panel:pointer-events-auto group-hover/panel:opacity-100",
                    TitleButton {
                        glyph: TitleGlyph::Refresh,
                        label: translate("common-refresh"),
                        on_press: move |_| {
                            let results = search.results.read();
                            let Some(results) = results.as_ref() else {
                                return;
                            };
                            if results.query.trim().is_empty() {
                                let _ = send(&ExplorerSearchClear);
                                return;
                            }
                            let _ = send(&ExplorerSearchRequest {
                                query: results.query.clone(),
                                regex: results.regex,
                                case_sensitive: results.case_sensitive,
                                whole_word: results.whole_word,
                            });
                        },
                    }
                    TitleButton {
                        glyph: TitleGlyph::Clear,
                        label: translate("editor-search-clear"),
                        on_press: move |_| {
                            let _ = send(&ExplorerSearchClear);
                            let _ = send(&ExplorerPanelViewSet { search: false });
                        },
                    }
                    TitleButton {
                        glyph: TitleGlyph::CollapseAll,
                        label: translate("common-collapse-all"),
                        on_press: move |_| {
                            let _ = send(&ExplorerSearchCollapseAll);
                        },
                    }
                }
            }
            if let Some(summary) = summary {
                div { class: "shrink-0 px-3 py-1 text-[10px] text-muted-foreground", "{summary}" }
            }
            div {
                class: "{FILE_TREE_LIST_GROUP} relative flex min-h-0 flex-1 flex-col overflow-hidden",
                if has_results || loading_more {
                    SearchResultsVirtualList {
                        results: current,
                        has_more,
                        loading_more,
                        viewport_height: SEARCH_DEFAULT_VIEWPORT,
                        search,
                        hit_focus,
                        on_load_more: move |_| {
                            let _ = send(&ExplorerSearchLoadMoreRequest);
                        },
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
            oncompositionstart: move |_| {
                let _ = ImeComposition::from((ime, true));
            },
            oncompositionend: move |_| {
                let _ = ImeComposition::from((ime, false));
            },
            vmux_ui::components::manager::ManagerSearchRow { ManagerSearch {
                id: Some(SEARCH_INPUT_ID.to_string()),
                value: query,
                placeholder: translate("editor-find-in-files-placeholder"),
                onsearch: move |query: String| {
                    let searching = !query.trim().is_empty();
                    let _ = send(&ExplorerSearchDraftRequest {
                        query,
                        regex,
                        case_sensitive,
                        whole_word,
                    });
                    if searching != (view() == SidebarView::Search) {
                        let _ = send(&ExplorerPanelViewSet { search: searching });
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    if ImeKeyHandled::from((ime, &event)).0 {
                        return;
                    }
                    match event.key() {
                        Key::Enter => {
                            event.prevent_default();
                            let results = search.results.read();
                            let Some(results) = results.as_ref() else {
                                return;
                            };
                            if results.query.trim().is_empty() {
                                let _ = send(&ExplorerSearchClear);
                                return;
                            }
                            let _ = send(&ExplorerSearchRequest {
                                query: results.query.clone(),
                                regex: results.regex,
                                case_sensitive: results.case_sensitive,
                                whole_word: results.whole_word,
                            });
                        }
                        Key::Escape => {
                            event.prevent_default();
                            let _ = send(&ExplorerSearchClear);
                            let _ = send(&ExplorerPanelViewSet { search: false });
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
                        onclick: move |_| {
                            let _ = send(&ExplorerSearchDraftRequest {
                                query: case_query.clone(),
                                regex,
                                case_sensitive: !case_sensitive,
                                whole_word,
                            });
                        },
                        trailing: rsx! { if case_sensitive { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                    DropdownOption {
                        label: translate("editor-find-whole-word"), selected: whole_word,
                        onclick: move |_| {
                            let _ = send(&ExplorerSearchDraftRequest {
                                query: whole_query.clone(),
                                regex,
                                case_sensitive,
                                whole_word: !whole_word,
                            });
                        },
                        trailing: rsx! { if whole_word { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                    DropdownOption {
                        label: translate("editor-find-regex"), selected: regex,
                        onclick: move |_| {
                            let _ = send(&ExplorerSearchDraftRequest {
                                query: query.clone(),
                                regex: !regex,
                                case_sensitive,
                                whole_word,
                            });
                        },
                        trailing: rsx! { if regex { LineIconView { icon: LineIcon::Check, class: "size-3" } } },
                    }
                }
            }
        }
    }
}
