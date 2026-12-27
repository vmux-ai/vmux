use super::files::Chevron;
use crate::ui::state::FileUi;

use dioxus::prelude::*;
use vmux_contract::event::*;
use vmux_ui::components::context_menu::FloatingContextMenu;
use vmux_ui::components::dialog::{ConfirmDialog, PromptDialog};
use vmux_ui::components::tree_row::{
    FILE_TREE_LIST_GROUP, FILE_TREE_ROW_BASE, FILE_TREE_STICKY_SURFACE, TreeRowAccent,
};
use vmux_ui::components::virtual_list::{
    VirtualList, VirtualListRow, VirtualRange, VirtualScrollAlign,
};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::files::TreeIndentGuides;
use super::rows::{StickySection, TreeFocus};
use super::{OutlineGlyph, TreeMenu};

const OUTLINE_ROW_HEIGHT: f64 = 22.0;
const OUTLINE_OVERSCAN: usize = 6;
const OUTLINE_DEFAULT_VIEWPORT: f64 = 260.0;

#[component]
pub(super) fn ExplorerOutlineSection(
    caret_line: u32,
    show_files: bool,
    show_outline: bool,
    outline_focus: TreeFocus,
    outline_sticky: StickySection,
) -> Element {
    let outline_state = FileUi::current().use_value(|state| state.explorer.outline.as_ref());
    let items = outline_state
        .read()
        .as_ref()
        .map(|outline| outline.items.clone())
        .unwrap_or_default();
    let mut depths = Vec::with_capacity(items.len());
    for row in &items {
        depths.push(row.depth);
    }
    let mut sticky_outline = Vec::new();
    for index in StickySection::ancestor_chain(&depths, (outline_sticky.top)()) {
        sticky_outline.push(items[index].clone());
    }
    let focused_symbol = outline_focus.key.cloned();
    let section_class = if show_outline && !items.is_empty() {
        if show_files {
            "flex min-h-0 max-h-[42%] shrink-0 flex-col overflow-hidden"
        } else {
            "flex min-h-0 flex-1 flex-col overflow-hidden"
        }
    } else {
        "shrink-0"
    };

    rsx! {
        div { class: "{section_class}",
            SectionHeader {
                title: translate("editor-outline"),
                open: show_outline,
                on_toggle: EventHandler::new(move |_| {
                    let _ = send(&ExplorerOutlineToggle);
                }),
            }
            if show_outline && !items.is_empty() {
                div {
                    class: "{FILE_TREE_LIST_GROUP} relative flex min-h-0 flex-1 flex-col overflow-hidden",
                    StickyOutline {
                        rows: sticky_outline,
                        on_pick: move |row: OutlineRow| {
                            outline_focus.at(TreeFocus::outline_key(&row));
                            TreeFocus::goto_line(row.line);
                        },
                    }
                    ExplorerOutlineVirtualList {
                        items,
                        caret_line,
                        focused_symbol,
                        viewport_height: OUTLINE_DEFAULT_VIEWPORT,
                        outline_focus,
                        on_range_change: Some(EventHandler::new(move |range: VirtualRange| {
                            let visible_top = if range.start == 0 {
                                0
                            } else {
                                range.start.saturating_add(OUTLINE_OVERSCAN)
                            };
                            outline_sticky.set_top(visible_top);
                        })),
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn ExplorerOutlineVirtualList(
    items: Vec<OutlineRow>,
    caret_line: u32,
    focused_symbol: String,
    viewport_height: f64,
    outline_focus: TreeFocus,
    #[props(default)] on_range_change: Option<EventHandler<VirtualRange>>,
) -> Element {
    let caret_symbol = TreeFocus::caret_symbol(&items, caret_line);
    let mut keys = Vec::with_capacity(items.len());
    let mut caret_index = None;
    let mut focused_index = None;
    for (index, row) in items.iter().enumerate() {
        let key = TreeFocus::outline_key(row);
        if key == caret_symbol && caret_index.is_none() {
            caret_index = Some(index);
        }
        if key == focused_symbol && focused_index.is_none() {
            focused_index = Some(index);
        }
        keys.push(key);
    }
    let mut pinned_indices = Vec::new();
    if let Some(index) = focused_index {
        pinned_indices.push(index);
    }
    if let Some(index) = caret_index
        && !pinned_indices.contains(&index)
    {
        pinned_indices.push(index);
    }
    let scroll_to_index = focused_index.or(caret_index);
    let item_count = items.len();
    let render_items = items;

    rsx! {
        VirtualList {
            id: "explorer-outline-list".to_string(),
            role: "tree".to_string(),
            item_role: "treeitem".to_string(),
            class: "min-h-0 flex-1 max-h-none! pb-2".to_string(),
            item_count,
            item_height: OUTLINE_ROW_HEIGHT,
            viewport_height,
            overscan: OUTLINE_OVERSCAN,
            scroll_to_index,
            scroll_align: VirtualScrollAlign::Nearest,
            pinned_indices,
            on_range_change,
            render_row: move |vrow: VirtualListRow| {
                let Some(row) = render_items.get(vrow.index) else {
                    return rsx! {};
                };
                rsx! {
                    ExplorerOutlineItemRow {
                        row: row.clone(),
                        caret_symbol: caret_symbol.clone(),
                        focused_symbol: focused_symbol.clone(),
                        keys: keys.clone(),
                        outline_focus,
                    }
                }
            },
        }
    }
}

#[component]
fn ExplorerOutlineItemRow(
    row: OutlineRow,
    caret_symbol: String,
    focused_symbol: String,
    keys: Vec<String>,
    outline_focus: TreeFocus,
) -> Element {
    let line = row.line;
    let key = TreeFocus::outline_key(&row);
    let key_step = key.clone();
    let accent = TreeRowAccent::resolve(key == caret_symbol, key == focused_symbol);
    let pad = (row.depth as u32) * 12 + 20;
    rsx! {
        div {
            id: "{TreeFocus::row_id(&key)}",
            tabindex: "-1",
            class: "{FILE_TREE_ROW_BASE} {accent.classes()}",
            style: "padding-left:{pad}px;",
            onkeydown: move |e: Event<KeyboardData>| {
                let forward = match e.key() {
                    Key::ArrowDown => true,
                    Key::ArrowUp => false,
                    Key::Enter => {
                        e.prevent_default();
                        e.stop_propagation();
                        TreeFocus::goto_line(line);
                        return;
                    }
                    _ => return,
                };
                e.prevent_default();
                e.stop_propagation();
                outline_focus.step(&keys, forward);
            },
            onclick: move |_| {
                outline_focus.at(key_step.clone());
                TreeFocus::goto_line(line);
            },
            TreeIndentGuides { depth: row.depth, base: 26 }
            OutlineGlyph { kind: row.kind }
            span { class: "truncate", "{row.name}" }
        }
    }
}

#[component]
pub(super) fn ExplorerContextMenu(
    current: TreeMenu,
    mut menu: Signal<Option<TreeMenu>>,
) -> Element {
    rsx! {
        FloatingContextMenu {
            open: true,
            x: current.x,
            y: current.y,
            clamp_x: Some(190.0),
            clamp_y: Some(220.0),
            on_dismiss: move |_| menu.set(None),
            if current.is_dir {
                button {
                    class: "flex w-full items-center rounded-md px-3 py-2 text-left transition-colors hover:bg-foreground/[0.08]",
                    onclick: {
                        let path = current.path.clone();
                        move |_| {
                            let _ = send(&ExplorerCreateFilePromptRequest { path: path.clone() });
                            menu.set(None);
                        }
                    },
                    {translate("editor-new-file")}
                }
                button {
                    class: "flex w-full items-center rounded-md px-3 py-2 text-left transition-colors hover:bg-foreground/[0.08]",
                    onclick: {
                        let path = current.path.clone();
                        move |_| {
                            let _ = send(&ExplorerCreateDirectoryPromptRequest {
                                path: path.clone(),
                            });
                            menu.set(None);
                        }
                    },
                    {translate("editor-new-folder")}
                }
                div { class: "mx-2 my-1 h-px bg-border" }
                button {
                    class: "flex w-full items-center rounded-md px-3 py-2 text-left transition-colors hover:bg-foreground/[0.08]",
                    onclick: {
                        let path = current.path.clone();
                        move |_| {
                            let _ = send(&ExplorerTreeRefresh { path: path.clone() });
                            menu.set(None);
                        }
                    },
                    {translate("common-refresh")}
                }
            }
            if !current.is_root {
                if current.is_dir {
                    div { class: "mx-2 my-1 h-px bg-border" }
                }
                button {
                    class: "flex w-full items-center rounded-md px-3 py-2 text-left transition-colors hover:bg-foreground/[0.08]",
                    onclick: {
                        let path = current.path.clone();
                        let name = current.name.clone();
                        move |_| {
                            let _ = send(&ExplorerRenamePromptRequest {
                                path: path.clone(),
                                name: name.clone(),
                            });
                            menu.set(None);
                        }
                    },
                    {translate("common-rename")}
                }
                button {
                    class: "flex w-full items-center rounded-md px-3 py-2 text-left text-red-600 transition-colors hover:bg-red-500/10 dark:text-red-300",
                    onclick: {
                        let path = current.path.clone();
                        let name = current.name.clone();
                        move |_| {
                            let _ = send(&ExplorerDeletePromptRequest {
                                path: path.clone(),
                                name: name.clone(),
                            });
                            menu.set(None);
                        }
                    },
                    {translate("common-delete")}
                }
            }
        }
    }
}

#[component]
pub(super) fn ExplorerPromptDialog(current: ExplorerPromptState) -> Element {
    let title = translate(&current.title_message_id);
    if current.destructive {
        return rsx! {
            ConfirmDialog {
                open: true,
                title,
                description: translate_with("editor-delete-confirm", &[("name", TranslationValue::String(&current.name))]),
                description_class: "text-xs leading-relaxed".to_string(),
                on_confirm: move |_| {
                    let _ = send(&ExplorerPromptSubmitRequest);
                },
                on_cancel: move |_| {
                    let _ = send(&ExplorerPromptDismissRequest);
                },
            }
        };
    }
    rsx! {
        PromptDialog {
            open: true,
            title,
            value: current.draft,
            on_input: move |draft| {
                let _ = send(&ExplorerPromptDraftRequest { draft });
            },
            on_submit: move |_| {
                let _ = send(&ExplorerPromptSubmitRequest);
            },
            on_dismiss: move |_| {
                let _ = send(&ExplorerPromptDismissRequest);
            },
        }
    }
}

#[component]
pub(super) fn SectionHeader(
    title: String,
    open: bool,
    on_toggle: EventHandler<()>,
    #[props(default = rsx! {})] trailing: Element,
) -> Element {
    rsx! {
        div {
            class: "group/section flex h-7 shrink-0 items-center gap-1 px-3 cursor-default text-[11px] font-bold uppercase tracking-wide text-foreground/70 transition-colors hover:text-foreground",
            onclick: move |_| on_toggle.call(()),
            Chevron { expanded: open, loading: false }
            span { class: "min-w-0 flex-1 truncate", "{title}" }
            {trailing}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum TitleGlyph {
    NewFile,
    NewFolder,
    Refresh,
    CollapseAll,
    Clear,
}

impl TitleGlyph {
    fn line_icon(self) -> Option<LineIcon> {
        match self {
            Self::NewFile => Some(LineIcon::FilePlus),
            Self::NewFolder => Some(LineIcon::FolderPlus),
            Self::Refresh => Some(LineIcon::RefreshCw),
            Self::CollapseAll | Self::Clear => None,
        }
    }

    fn paths(self) -> &'static [&'static str] {
        match self {
            Self::CollapseAll => &["m7 20 5-5 5 5", "m7 4 5 5 5-5"],
            Self::Clear => &[
                "M20 12a8 8 0 1 1-16 0 8 8 0 0 1 16 0Z",
                "m6.34 6.34 11.32 11.32",
            ],
            Self::NewFile | Self::NewFolder | Self::Refresh => &[],
        }
    }
}

#[component]
pub(super) fn TitleButton(glyph: TitleGlyph, label: String, on_press: EventHandler<()>) -> Element {
    rsx! {
        button {
            class: "flex h-5 w-5 shrink-0 items-center justify-center rounded text-foreground/55 outline-none transition-colors hover:bg-foreground/[0.12] hover:text-foreground focus-visible:bg-foreground/[0.12] focus-visible:text-foreground",
            title: "{label}",
            onclick: move |e: Event<MouseData>| {
                e.stop_propagation();
                on_press.call(());
            },
            TitleButtonIcon { glyph }
        }
    }
}

#[component]
pub(super) fn TitleButtonIcon(glyph: TitleGlyph) -> Element {
    if let Some(icon) = glyph.line_icon() {
        return rsx! { LineIconView { icon, class: "h-3.5 w-3.5".to_string() } };
    }
    rsx! {
        svg {
            class: "h-3.5 w-3.5",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "1.8",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            for d in glyph.paths() {
                path { key: "{d}", d: "{d}" }
            }
        }
    }
}

#[component]
pub(super) fn StickyOverlay(children: Element) -> Element {
    rsx! {
        div { class: "sticky top-0 z-[12] h-0",
            div { class: "absolute inset-x-0 top-0 {FILE_TREE_STICKY_SURFACE}", {children} }
        }
    }
}

#[component]
pub(super) fn StickyFolders(rows: Vec<TreeRow>, on_pick: EventHandler<String>) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        StickyOverlay {
            for row in rows {
                StickyFolderRow { key: "{row.path}", row, on_pick }
            }
        }
    }
}

#[component]
fn StickyFolderRow(row: TreeRow, on_pick: EventHandler<String>) -> Element {
    let pad = u32::from(row.depth) * 12 + 8;
    let path = row.path.clone();
    rsx! {
        div {
            class: "flex h-[22px] items-center gap-1 px-1 cursor-default text-foreground/80 transition-colors duration-100 hover:bg-foreground/[0.08]",
            style: "padding-left:{pad}px;",
            title: "{row.path}",
            onclick: move |_| on_pick.call(path.clone()),
            Chevron { expanded: true, loading: false }
            span { class: "truncate", "{row.name}" }
        }
    }
}

#[component]
pub(super) fn StickyOutline(rows: Vec<OutlineRow>, on_pick: EventHandler<OutlineRow>) -> Element {
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        StickyOverlay {
            for row in rows {
                StickyOutlineRow { key: "{TreeFocus::outline_key(&row)}", row, on_pick }
            }
        }
    }
}

#[component]
fn StickyOutlineRow(row: OutlineRow, on_pick: EventHandler<OutlineRow>) -> Element {
    let pad = u32::from(row.depth) * 12 + 20;
    let picked = row.clone();
    rsx! {
        div {
            class: "flex h-[22px] items-center gap-1 px-1 cursor-default text-foreground/80 transition-colors duration-100 hover:bg-foreground/[0.08]",
            style: "padding-left:{pad}px;",
            onclick: move |_| on_pick.call(picked.clone()),
            OutlineGlyph { kind: row.kind }
            span { class: "truncate", "{row.name}" }
        }
    }
}
