use crate::ui::state::FileUi;

use dioxus::prelude::*;
use vmux_contract::event::*;
use vmux_ui::components::tree_row::{FILE_TREE_LIST_GROUP, FILE_TREE_ROW_BASE, TreeRowAccent};
use vmux_ui::components::tree_view::{FlatTreeRow, VirtualTree};
use vmux_ui::components::virtual_list::{VirtualListRow, VirtualRange};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::outline::{SectionHeader, StickyFolders, TitleButton, TitleGlyph};
use super::rows::{ExplorerRowId, StickyAncestors, StickySection, TreeFocus, TreeRows};
use super::{ExplorerTreeSkeleton, MotionRow, TreeMenu};

const EXPLORER_TREE_ROW_HEIGHT: f64 = 22.0;
const EXPLORER_TREE_OVERSCAN: usize = 6;
const EXPLORER_TREE_DEFAULT_VIEWPORT: f64 = 440.0;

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
            id: "{ExplorerRowId::from(root_path.as_str()).0}",
            tabindex: "-1",
            class: if current_path == root_path { "shrink-0 vmux-directory-selection outline-none" } else { "shrink-0 outline-none" },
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
    show_files: bool,
    tree: TreeRows,
    mut tree_focus: TreeFocus,
    mut files_sticky: StickySection,
    menu: Signal<Option<TreeMenu>>,
) -> Element {
    let ui = FileUi::from(());
    let tree_state = ui
        .binding
        .use_selector(|state| state.explorer.explorer_tree.clone());
    let focus_state = ui
        .binding
        .use_selector(|state| state.explorer.explorer_focus.clone());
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
    let mut depths = Vec::with_capacity(rows.len());
    for motion in &rows {
        depths.push(motion.row.depth);
    }
    let mut sticky_files = Vec::new();
    for index in StickyAncestors::from((depths.as_slice(), (files_sticky.top)())).0 {
        sticky_files.push(rows[index].row.clone());
    }
    let focused_path = tree_focus.key.cloned();
    let tree_empty = rows.is_empty();
    let tree_unpainted = !rows.iter().any(|row| row.visible);
    let section_class = if show_files {
        "flex min-h-0 flex-1 flex-col overflow-hidden"
    } else {
        "shrink-0"
    };

    rsx! {
        div { class: "{section_class}",
            ExplorerFilesHeader {
                root_name,
                root_path,
                current_path: current_path.clone(),
                show_files,
                tree_focus,
                menu,
            }
            if show_files {
                div {
                    class: "{FILE_TREE_LIST_GROUP} relative flex min-h-0 flex-1 flex-col overflow-hidden",
                    StickyFolders {
                        rows: sticky_files,
                        on_pick: move |path: String| {
                            tree_focus.key.set(path);
                        },
                    }
                    if tree_empty || tree_unpainted {
                        if root_loading || !tree_empty {
                            ExplorerTreeSkeleton {}
                        } else {
                            div { class: "flex h-6 items-center px-3 text-foreground/45",
                                {translate("editor-explorer-empty")}
                            }
                        }
                    } else {
                        ExplorerFilesVirtualTree {
                            rows,
                            current_path,
                            focused_path,
                            viewport_height: EXPLORER_TREE_DEFAULT_VIEWPORT,
                            tree_focus,
                            menu,
                            on_range_change: Some(EventHandler::new(move |range: VirtualRange| {
                                let visible_top = if range.start == 0 {
                                    0
                                } else {
                                    range.start.saturating_add(EXPLORER_TREE_OVERSCAN)
                                };
                                if *files_sticky.top.peek() != visible_top {
                                    files_sticky.top.set(visible_top);
                                }
                            })),
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ExplorerFilesVirtualTree(
    rows: Vec<MotionRow>,
    current_path: String,
    focused_path: String,
    viewport_height: f64,
    mut tree_focus: TreeFocus,
    menu: Signal<Option<TreeMenu>>,
    #[props(default)] on_range_change: Option<EventHandler<VirtualRange>>,
) -> Element {
    let flat_rows: Vec<FlatTreeRow> = rows
        .iter()
        .map(|motion| FlatTreeRow {
            id: motion.row.path.clone(),
            label: motion.row.name.clone(),
            badge: None,
            depth: usize::from(motion.row.depth),
            has_children: motion.row.is_dir,
            expanded: motion.row.expanded,
        })
        .collect();
    let selected_id = if !focused_path.is_empty() {
        Some(focused_path.clone())
    } else if !current_path.is_empty() {
        Some(current_path.clone())
    } else {
        None
    };
    let activate_rows = rows.clone();
    let render_rows = rows;
    let total_rows = render_rows.len();

    rsx! {
        VirtualTree {
            rows: flat_rows,
            selected_id,
            row_height: EXPLORER_TREE_ROW_HEIGHT,
            viewport_height,
            overscan: EXPLORER_TREE_OVERSCAN,
            class: "min-h-0 flex-1 rounded-none! bg-transparent! ring-0! focus-visible:ring-0! [&>[data-vmux-virtual-list]]:h-full [&>[data-vmux-virtual-list]]:max-h-none!".to_string(),
            on_range_change,
            on_toggle_expand: move |path: String| {
                let _ = send(&ExplorerTreeToggle { path });
            },
            on_select: move |path: String| {
                tree_focus.key.set(path);
            },
            on_activate: move |path: String| {
                tree_focus.key.set(path.clone());
                let is_dir = activate_rows
                    .iter()
                    .find(|motion| motion.row.path == path)
                    .is_some_and(|motion| motion.row.is_dir);
                if is_dir {
                    let _ = send(&ExplorerTreeToggle { path });
                } else {
                    let _ = send(&FileOpenEvent { path });
                }
            },
            render_row: Some(Callback::new(move |(vrow, _flat): (VirtualListRow, FlatTreeRow)| {
                let Some(motion) = render_rows.get(vrow.index) else {
                    return rsx! {};
                };
                rsx! {
                    ExplorerTreeItemRow {
                        motion: motion.clone(),
                        row_index: vrow.index,
                        total_rows,
                        current_path: current_path.clone(),
                        focused_path: focused_path.clone(),
                        tree_focus,
                        menu,
                    }
                }
            })),
        }
    }
}

#[component]
pub(super) fn ExplorerTreeItemRow(
    motion: MotionRow,
    row_index: usize,
    total_rows: usize,
    current_path: String,
    focused_path: String,
    mut tree_focus: TreeFocus,
    mut menu: Signal<Option<TreeMenu>>,
) -> Element {
    let row = motion.row;
    let path_click = row.path.clone();
    let path_prefetch = row.path.clone();
    let path_menu = row.path.clone();
    let name_menu = row.name.clone();
    let is_dir = row.is_dir;
    let is_selected = row.path == current_path || row.path == focused_path;
    let accent = <&str>::from(TreeRowAccent::from((
        row.path == current_path,
        row.path == focused_path,
    )));
    let pad = (row.depth as u32) * 12 + 8;
    let level = usize::from(row.depth).saturating_add(1);
    let motion_class = if motion.visible {
        "opacity-100 translate-y-0 transition-[opacity,translate] duration-150 ease-out"
    } else {
        "pointer-events-none opacity-0 -translate-y-1 transition-[opacity,translate] duration-150 ease-out"
    };
    rsx! {
        div { class: "{motion_class}",
            div { class: "min-h-0 overflow-hidden",
                div {
                    id: "{ExplorerRowId::from(row.path.as_str()).0}",
                    role: "treeitem",
                    aria_level: "{level}",
                    aria_setsize: "{total_rows}",
                    aria_posinset: "{row_index + 1}",
                    aria_expanded: is_dir.then_some(row.expanded),
                    aria_selected: is_selected,
                    tabindex: "-1",
                    class: "{FILE_TREE_ROW_BASE} {accent}",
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
                        tree_focus.key.set(path_menu.clone());
                        menu.set(Some(TreeMenu {
                            path: path_menu.clone(),
                            name: name_menu.clone(),
                            is_dir,
                            is_root: false,
                            x: coordinates.x,
                            y: coordinates.y,
                        }));
                    },
                    onclick: move |_| {
                        tree_focus.key.set(path_click.clone());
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
