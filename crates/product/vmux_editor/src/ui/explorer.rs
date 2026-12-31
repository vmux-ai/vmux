#![allow(non_snake_case)]

use search::SearchInput;
use vmux_ui::hooks::{send, use_ui_selector, use_versioned_effect};
use vmux_ui::i18n::{TranslationValue, translate_with};

use dioxus::prelude::*;
use vmux_contract::event::*;
use vmux_ui::components::skeleton::Skeleton;

use super::state::{FileUi, use_file_ui_field};
use files::ExplorerFilesSection;
use outline::{ExplorerContextMenu, ExplorerOutlineSection, ExplorerPromptDialog};
use rows::{StickySection, TreeFocus, TreeFocusSchedule, TreeRows, TreeRowsReconcile};
use search::{SearchState, SearchView};

mod files;
mod outline;
mod rows;
mod search;
mod search_results;
#[cfg(test)]
mod tests;

pub const SEARCH_INPUT_ID: &str = "explorer-search-input";

#[component]
pub fn ExplorerPanel(
    visible: Memo<bool>,
    caret_line: u32,
    view: ReadSignal<SidebarView>,
) -> Element {
    let notice = use_ui_selector(FileUi::from(()).binding, |state: &FileUiState| {
        Some(state.explorer.explorer_notice.clone())
    });
    let panel = use_ui_selector(FileUi::from(()).binding, |state| {
        state.explorer.explorer_panel
    });
    let prompt = use_ui_selector(FileUi::from(()).binding, |state| {
        Some(state.explorer.explorer_prompt.clone())
    });
    let results = use_ui_selector(FileUi::from(()).binding, |state| {
        Some(state.explorer.explorer_search.clone())
    });
    let search = SearchState {
        results: results.into(),
    };
    let rows = use_signal(Vec::<MotionRow>::new);
    let tree = TreeRows {
        rows,
        generation: use_signal(|| 0u32),
    };
    let mut focus_generation = use_signal(|| 0u32);
    let files_sticky = StickySection {
        top: use_signal(|| 0usize),
    };
    let outline_sticky = StickySection {
        top: use_signal(|| 0usize),
    };
    let mut tree_focus = TreeFocus {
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
            let id = focus_generation.peek().wrapping_add(1);
            focus_generation.set(id);
        }
    });

    let mut tree_event = use_file_ui_field(FileUi::from(()), |state| {
        state.explorer.explorer_tree.as_ref()
    });
    use_effect(move || {
        if let Some(e) = tree_event.next() {
            let () = From::from(TreeRowsReconcile(tree, e.rows));
        }
    });
    let focus_event = use_ui_selector(FileUi::from(()).binding, |state| {
        state.explorer.explorer_focus.clone()
    });
    use_versioned_effect(
        move || {
            let focus = focus_event()?;
            Some((focus.revision, (focus.path, focus.reveal)))
        },
        move |(path, reveal)| {
            if visible() {
                tree_focus.key.set(path.clone());
                let () = From::from(TreeFocusSchedule {
                    path,
                    generation: focus_generation,
                    reveal,
                });
            }
        },
    );

    rsx! {
        div { class: "group/panel relative flex h-full w-full flex-col overflow-hidden bg-background font-sans text-xs text-foreground select-none",
            SearchInput { search, view }
            SearchView { view, search }
            div {
                class: if view() == SidebarView::Search {
                    "hidden"
                } else {
                    "group/tree flex min-h-0 flex-1 flex-col overflow-hidden"
                },
                ExplorerFilesSection {
                    show_files,
                    tree,
                    tree_focus,
                    files_sticky,
                    menu,
                }
                ExplorerOutlineSection {
                    caret_line,
                    show_files,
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
