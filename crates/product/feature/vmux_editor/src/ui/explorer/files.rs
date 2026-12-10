use super::SidebarView;
use crate::ui::state::FileUi;
use vmux_ui::platform::Platform;
use vmux_ui::scroll::ScrollIntoView;

use dioxus::prelude::*;
use vmux_ecs::event::*;
use vmux_ui::components::tree_row::{FILE_TREE_LIST_GROUP, FILE_TREE_ROW_BASE, TreeRowAccent};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::outline::{SectionHeader, StickyFolders, TitleButton, TitleGlyph};
use super::rows::{StickySection, TreeFocus, TreeRows};
use super::{ExplorerTreeSkeleton, MotionRow, TreeMenu};

#[component]
pub(super) fn ExplorerFilesHeader(
    root_name: String,
    root_path: String,
    current_path: String,
    show_files: bool,
    tree_focus: TreeFocus,
    mut menu: Signal<Option<TreeMenu>>,
) -> Element {
    let root_menu_path = root_path.clone();
    let root_menu_name = root_name.clone();
    let root_refresh_path = root_path.clone();
    rsx! {
        div {
            id: "{TreeFocus::row_id(&root_path)}",
            tabindex: "-1",
            class: if current_path == root_path { "vmux-directory-selection outline-none" } else { "outline-none" },
            oncontextmenu: move |e: Event<MouseData>| {
                e.prevent_default();
                let coordinates = e.client_coordinates();
                menu.set(Some(TreeMenu {
                    path: root_menu_path.clone(),
                    name: root_menu_name.clone(),
                    is_dir: true,
                    is_root: true,
                    x: coordinates.x,
                    y: coordinates.y,
                }));
            },
            SectionHeader {
                title: root_name,
                open: show_files,
                on_toggle: EventHandler::new(move |_| {
                    let _ = send(&ExplorerFilesToggle);
                }),
                trailing: rsx! {
                    div {
                        class: "pointer-events-none ml-auto flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity duration-100 focus-within:pointer-events-auto focus-within:opacity-100 group-hover/section:pointer-events-auto group-hover/section:opacity-100",
                        TitleButton {
                            glyph: TitleGlyph::NewFile,
                            label: translate("editor-new-file"),
                            on_press: move |_| {
                                let focus = tree_focus.key.peek().clone();
                                let _ = send(&ExplorerCreateFilePromptRequest { path: focus });
                            },
                        }
                        TitleButton {
                            glyph: TitleGlyph::NewFolder,
                            label: translate("editor-new-folder"),
                            on_press: move |_| {
                                let focus = tree_focus.key.peek().clone();
                                let _ = send(&ExplorerCreateDirectoryPromptRequest { path: focus });
                            },
                        }
                        TitleButton {
                            glyph: TitleGlyph::Refresh,
                            label: translate("common-refresh"),
                            on_press: move |_| {
                                let _ = send(&ExplorerTreeRefresh {
                                    path: root_refresh_path.clone(),
                                });
                            },
                        }
                        TitleButton {
                            glyph: TitleGlyph::CollapseAll,
                            label: translate("common-collapse-all"),
                            on_press: move |_| {
                                let _ = send(&ExplorerCollapseAll);
                            },
                        }
                    }
                },
            }
        }
    }
}

#[component]
pub(super) fn ExplorerFilesSection(
    visible: Memo<bool>,
    view: ReadSignal<SidebarView>,
    show_files: bool,
    tree: TreeRows,
    tree_focus: TreeFocus,
    files_sticky: StickySection,
    menu: Signal<Option<TreeMenu>>,
) -> Element {
    let tree_state = FileUi::current().use_value(|state| state.explorer.explorer_tree.as_ref());
    let focus_state = FileUi::current().use_value(|state| state.explorer.explorer_focus.as_ref());
    let root_name = tree_state
        .read()
        .as_ref()
        .map(|tree| tree.root_name.clone())
        .unwrap_or_else(|| translate("editor-explorer"));
    let root_path = tree_state
        .read()
        .as_ref()
        .map(|tree| tree.root_path.clone())
        .unwrap_or_default();
    let current_path = focus_state
        .read()
        .as_ref()
        .map(|focus| focus.path.clone())
        .filter(|path| !path.is_empty())
        .or_else(|| {
            tree_state
                .read()
                .as_ref()
                .map(|tree| tree.current_path.clone())
        })
        .unwrap_or_default();
    let root_loading = tree_state.read().as_ref().is_none_or(|tree| tree.loading);
    let rows = (tree.rows)();
    use_effect(use_reactive!(|show_files| {
        let _layout = (
            visible(),
            view().is_search(),
            show_files,
            tree.rows.read().len(),
        );
        spawn(async move {
            Platform::sleep(TreeRows::MOTION_MS + 60).await;
            files_sticky.measure();
        });
    }));
    let files_body = if show_files {
        "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-200 ease-out"
    } else {
        "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-200 ease-out"
    };
    let mut depths = Vec::with_capacity(rows.len());
    for motion in &rows {
        depths.push(motion.row.depth);
    }
    let mut sticky_files = Vec::new();
    for index in StickySection::ancestor_chain(&depths, (files_sticky.top)()) {
        sticky_files.push(rows[index].row.clone());
    }
    let focused_path = tree_focus.key.cloned();
    let tree_empty = rows.is_empty();
    let tree_unpainted = !rows.iter().any(|row| row.visible);

    rsx! {
        ExplorerFilesHeader {
            root_name,
            root_path,
            current_path: current_path.clone(),
            show_files,
            tree_focus,
            menu,
        }
        StickyFolders {
            rows: sticky_files,
            on_pick: move |path: String| {
                ScrollIntoView::nearest(&TreeFocus::row_id(&path));
            },
        }
        div { class: "{files_body}",
            div {
                class: "{FILE_TREE_LIST_GROUP} min-h-0 overflow-hidden",
                onmounted: move |event: Event<MountedData>| files_sticky.mounted(event.data()),
                if tree_empty || tree_unpainted {
                    if root_loading || !tree_empty {
                        ExplorerTreeSkeleton {}
                    } else {
                        div { class: "flex h-6 items-center px-3 text-foreground/45",
                            {translate("editor-explorer-empty")}
                        }
                    }
                }
                for motion in rows {
                    ExplorerTreeItemRow {
                        key: "{motion.row.path}",
                        motion,
                        current_path: current_path.clone(),
                        focused_path: focused_path.clone(),
                        tree,
                        tree_focus,
                        menu,
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ExplorerTreeItemRow(
    motion: MotionRow,
    current_path: String,
    focused_path: String,
    tree: TreeRows,
    tree_focus: TreeFocus,
    mut menu: Signal<Option<TreeMenu>>,
) -> Element {
    let row = motion.row;
    let path_click = row.path.clone();
    let path_key = row.path.clone();
    let path_prefetch = row.path.clone();
    let path_menu = row.path.clone();
    let name_menu = row.name.clone();
    let is_dir = row.is_dir;
    let accent = TreeRowAccent::resolve(row.path == current_path, row.path == focused_path);
    let pad = (row.depth as u32) * 12 + 8;
    let motion_class = if motion.visible {
        "opacity-100 translate-y-0 transition-[opacity,translate] duration-150 ease-out"
    } else {
        "pointer-events-none opacity-0 -translate-y-1 transition-[opacity,translate] duration-150 ease-out"
    };
    rsx! {
        div { class: "{motion_class}",
            div { class: "min-h-0 overflow-hidden",
                div {
                    id: "{TreeFocus::row_id(&row.path)}",
                    tabindex: "-1",
                    class: "{FILE_TREE_ROW_BASE} {accent.classes()}",
                    style: "padding-left:{pad}px;",
                    title: "{row.path}",
                    onmouseenter: move |_| {
                        if is_dir {
                            let _ = send(&ExplorerTreePrefetch {
                                path: path_prefetch.clone(),
                            });
                        }
                    },
                    oncontextmenu: move |e: Event<MouseData>| {
                        e.prevent_default();
                        e.stop_propagation();
                        let coordinates = e.client_coordinates();
                        tree_focus.at(path_menu.clone());
                        menu.set(Some(TreeMenu {
                            path: path_menu.clone(),
                            name: name_menu.clone(),
                            is_dir,
                            is_root: false,
                            x: coordinates.x,
                            y: coordinates.y,
                        }));
                    },
                    onkeydown: move |e: Event<KeyboardData>| match e.key() {
                        Key::ArrowDown => {
                            e.prevent_default();
                            e.stop_propagation();
                            tree_focus.step(&tree.paths(), true);
                        }
                        Key::ArrowUp => {
                            e.prevent_default();
                            e.stop_propagation();
                            tree_focus.step(&tree.paths(), false);
                        }
                        Key::Enter => {
                            e.prevent_default();
                            e.stop_propagation();
                            if is_dir {
                                let _ = send(&ExplorerTreeToggle {
                                    path: path_key.clone(),
                                });
                            } else {
                                let _ = send(&FileOpenEvent {
                                    path: path_key.clone(),
                                });
                            }
                        }
                        _ => {}
                    },
                    onclick: move |_| {
                        tree_focus.at(path_click.clone());
                        if is_dir {
                            let _ = send(&ExplorerTreeToggle {
                                path: path_click.clone(),
                            });
                        } else {
                            let _ = send(&FileOpenEvent {
                                path: path_click.clone(),
                            });
                        }
                    },
                    TreeIndentGuides { depth: row.depth, base: 14 }
                    if is_dir {
                        Chevron { expanded: row.expanded, loading: row.loading }
                    } else {
                        span { class: "inline-block w-4 shrink-0" }
                    }
                    if !is_dir {
                        {rsx! { TypeIcon { path: row.path.to_string(), is_dir: false, class: "h-4 w-4 shrink-0 opacity-80" } }}
                    }
                    span { class: "truncate", "{row.name}" }
                }
            }
        }
    }
}

#[component]
pub(super) fn TreeIndentGuides(depth: u16, base: u32) -> Element {
    rsx! {
        for level in 0..depth {
            div {
                key: "{level}",
                class: "pointer-events-none absolute inset-y-0 w-px bg-foreground/20 opacity-0 transition-opacity duration-100 group-hover/tree:opacity-100",
                style: "left:{u32::from(level) * 12 + base}px;",
            }
        }
    }
}

#[component]
pub(super) fn Chevron(expanded: bool, loading: bool) -> Element {
    if loading {
        return rsx! {
            span { class: "inline-block h-3 w-3 shrink-0 animate-spin rounded-full border border-foreground/25 border-t-foreground/70" }
        };
    }
    let class = if expanded {
        "inline-block w-4 shrink-0 rotate-90 text-center text-base leading-none text-foreground/60 transition-[rotate] duration-150 ease-out"
    } else {
        "inline-block w-4 shrink-0 rotate-0 text-center text-base leading-none text-foreground/60 transition-[rotate] duration-150 ease-out"
    };
    rsx! {
        span { class: "{class}", "\u{203A}" }
    }
}
