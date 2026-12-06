use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest, BookmarkContextMenuRequest, BookmarkEditCloseRequest,
    BookmarkEditInputRequest, BookmarkEditState, BookmarkEditSubmitRequest,
    BookmarkFolderEditOpenRequest, BookmarkMenuRootRequest, BookmarkTextInputRequest,
};
use vmux_ecs::PageMetadata;
#[cfg(not(target_os = "macos"))]
use vmux_ui::components::context_menu::ContextMenuTrigger;
use vmux_ui::components::context_menu::{ContextMenu, ContextMenuContent};
use vmux_ui::components::dropdown::{Dropdown, DropdownAlign, DropdownOption, DropdownPopup};
use vmux_ui::components::icon::Icon;
use vmux_ui::components::motion::Collapsible;
use vmux_ui::components::sheet::{SHEET_SECTION, SheetHeaderAction, SheetHeaderChevron};
use vmux_ui::components::tree_row::{FILE_TREE_COLUMN, FILE_TREE_SCROLLER};
use vmux_ui::dom::DomCaret;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView, PageIconView};

use crate::event::{BookmarkTreeState, BookmarkUiState, SideSheetSectionRequest};
pub(super) use drag::{BookmarkDragItem, BookmarkDragState};
use drag::{
    BookmarkDragTarget, bookmark_drop_targeted, clear_bookmark_drop_target,
    set_bookmark_drop_target,
};
use entry::BookmarkEntry;
use folder::BookmarkFolder;
use pin::PinTile;

mod drag;
mod entry;
mod folder;
mod pin;

#[component]
pub(super) fn BookmarksSection(
    bookmarks: BookmarkUiState,
    edit: BookmarkEditState,
    pane_id: u64,
    expanded: bool,
) -> Element {
    let BookmarkUiState {
        pins,
        rows,
        folders: _,
        active_page,
    } = bookmarks;
    let drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let creating_folder = edit.create.open && edit.create.parent.is_none();
    let root_targeted = bookmark_drop_targeted(drag_state, &BookmarkDragTarget::Root);
    let root_drop_label = drag_state()
        .filter(|drag| drag.active)
        .map(|drag| match drag.item {
            BookmarkDragItem::Page { .. } => translate("layout-add-to-bookmarks"),
            BookmarkDragItem::Bookmark { .. }
            | BookmarkDragItem::Pin { .. }
            | BookmarkDragItem::Folder { .. } => translate("layout-move-to-bookmarks"),
        });
    let bookmarks_title = translate("layout-bookmarks");
    let new_folder_title = translate("layout-new-folder");
    let mut add_open = use_signal(|| false);
    let mut add_page = use_signal(|| None::<PageMetadata>);
    let active_page_for_add = active_page.clone();

    rsx! {
        div {
            "data-bookmark-drop": "root",
            class: "@container group relative z-30 {SHEET_SECTION}",
            oncontextmenu: move |e: Event<MouseData>| {
                e.prevent_default();
                let _ = send(&BookmarkMenuRootRequest);
            },
            div {
                "data-bookmark-drop": "root",
                onpointerenter: move |_| set_bookmark_drop_target(drag_state, BookmarkDragTarget::Root),
                onpointerleave: move |_| clear_bookmark_drop_target(drag_state, &BookmarkDragTarget::Root),
                class: if root_targeted {
                    "flex items-center rounded-md bg-foreground/10 ring-1 ring-inset ring-ring"
                } else {
                    "flex items-center rounded-md"
                },
                div { class: "flex min-w-0 flex-1 items-center gap-2 px-2 py-2 @max-[12rem]:gap-1 @max-[12rem]:px-1 @max-[12rem]:py-1.5",
                    Icon { class: "h-4 w-4 shrink-0 text-muted-foreground",
                        path { d: "M19 21l-7-5-7 5V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z" }
                    }
                    if let Some(label) = root_drop_label {
                        span { class: "min-w-0 flex-1 text-ui font-semibold text-foreground", "{label}" }
                    } else {
                        span { class: "min-w-0 flex-1 truncate whitespace-nowrap text-ui font-semibold text-foreground @max-[12rem]:sr-only", "{bookmarks_title}" }
                        Dropdown {
                            open: add_open(),
                            class: "shrink-0".to_string(),
                            on_dismiss: move |_| {
                                add_open.set(false);
                                add_page.set(None);
                            },
                            SheetHeaderAction {
                                label: translate("common-add"),
                                active: add_open(),
                                subtle: true,
                                onclick: move |event: MouseEvent| {
                                    event.prevent_default();
                                    event.stop_propagation();
                                    let next = !add_open();
                                    add_open.set(next);
                                    if !next {
                                        add_page.set(None);
                                    }
                                },
                                LineIconView { icon: LineIcon::Plus, class: "size-3.5 pointer-events-none".to_string() }
                            }
                            if add_open() {
                                DropdownPopup {
                                    align: DropdownAlign::End,
                                    class: "w-72 p-1",
                                    onclick: move |event: MouseEvent| event.stop_propagation(),
                                    if let Some(metadata) = add_page() {
                                        BookmarkPageForm {
                                            metadata,
                                            pane_id,
                                            onsubmit: move |metadata| {
                                                let _ = send(&BookmarkAddRequest {
                                                    metadata,
                                                    folder: None,
                                                });
                                                add_open.set(false);
                                                add_page.set(None);
                                            },
                                            oncancel: move |_| {
                                                add_open.set(false);
                                                add_page.set(None);
                                            },
                                        }
                                    } else {
                                        if let Some(metadata) = active_page_for_add.clone() {
                                            DropdownOption {
                                                label: translate("layout-bookmark-page"),
                                                selected: false,
                                                leading: rsx! {
                                                    LineIconView { icon: LineIcon::BookOpen, class: "size-3.5 shrink-0".to_string() }
                                                },
                                                onclick: move |_| add_page.set(Some(metadata.clone())),
                                            }
                                        }
                                        DropdownOption {
                                            label: new_folder_title.clone(),
                                            selected: false,
                                            leading: rsx! {
                                                Icon { class: "size-3.5 shrink-0",
                                                    path { d: "M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z" }
                                                }
                                            },
                                            onclick: move |_| {
                                                add_open.set(false);
                                                let _ = send(&BookmarkFolderEditOpenRequest {
                                                    parent: None,
                                                    draft: translate("layout-new-folder"),
                                                });
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "mr-2",
                    SheetHeaderChevron {
                    expanded,
                    label: bookmarks_title,
                    onclick: move |_| {
                        let _ = send(&SideSheetSectionRequest::new(
                            pane_id,
                            "bookmarks",
                            !expanded,
                        ));
                    },
                    }
                }
            }
            Collapsible { expanded,
                div { class: "pb-0 pt-0.5",
                    if !pins.is_empty() {
                        div {
                            "data-bookmark-drop": "",
                            class: "mb-1 grid w-full grid-cols-[repeat(auto-fill,2rem)] justify-center gap-1.5",
                            for (index, pin) in pins.iter().enumerate() {
                                PinTile {
                                    key: "{pin.row.uuid}",
                                    row: pin.row.clone(),
                                    index,
                                    active: pin.active,
                                }
                            }
                        }
                    }
                    div { class: "px-1.5",
                        if creating_folder {
                            div { class: "flex h-9 items-center gap-2 rounded-md border border-transparent px-2",
                                Icon { class: "h-4 w-4 shrink-0 text-muted-foreground",
                                    path { d: "M4 20h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13c0 1.1.9 2 2 2Z" }
                                }
                                BookmarkEditInput {
                                    draft: edit.create.draft.clone(),
                                    class: "min-w-0 flex-1 bg-transparent text-ui font-medium text-foreground outline-none".to_string(),
                                    placeholder: translate("layout-folder-name"),
                                    aria_label: translate("layout-folder-name"),
                                }
                            }
                        }
                        if pins.is_empty() && rows.is_empty() && !creating_folder {
                            div { class: "px-2 py-2 text-ui-xs text-muted-foreground", {translate("layout-no-pins-bookmarks")} }
                        } else {
                            div { class: FILE_TREE_SCROLLER,
                            div { class: "{FILE_TREE_COLUMN} gap-1",
                                for node in rows.iter() {
                                    match node {
                                        BookmarkTreeState::Folder(folder) => rsx! {
                                            BookmarkFolder {
                                                key: "{folder.uuid}",
                                                folder: folder.clone(),
                                                active_page: active_page.clone(),
                                                edit: edit.clone(),
                                            }
                                        },
                                        BookmarkTreeState::Entry(entry) => rsx! {
                                            BookmarkEntry {
                                                key: "{entry.row.uuid}",
                                                entry: entry.clone(),
                                                edit: edit.clone(),
                                            }
                                        },
                                    }
                                }
                            }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct BookmarkPageDraft {
    metadata: PageMetadata,
    title: String,
    url: String,
}

impl BookmarkPageDraft {
    fn new(metadata: PageMetadata) -> Self {
        Self {
            title: metadata.title.clone(),
            url: metadata.url.clone(),
            metadata,
        }
    }

    fn page(&self) -> Option<PageMetadata> {
        let url = self.url.trim();
        if url.is_empty() {
            return None;
        }
        let title = self.title.trim();
        Some(PageMetadata {
            title: if title.is_empty() { url } else { title }.to_string(),
            url: url.to_string(),
            icon: self.metadata.icon.clone(),
            bg_color: self.metadata.bg_color.clone(),
        })
    }
}

#[component]
fn BookmarkPageForm(
    metadata: PageMetadata,
    pane_id: u64,
    onsubmit: EventHandler<PageMetadata>,
    oncancel: EventHandler<()>,
) -> Element {
    let mut draft = use_signal(|| BookmarkPageDraft::new(metadata));
    let title_id = use_hook(|| format!("vmux-bookmark-title-{pane_id}"));
    let mounted_id = title_id.clone();
    rsx! {
        form {
            class: "flex min-w-0 flex-col gap-1",
            onsubmit: move |event| {
                event.prevent_default();
                if let Some(page) = draft().page() {
                    set_bookmark_text_input_active(false);
                    onsubmit.call(page);
                }
            },
            onkeydown: move |event: KeyboardEvent| {
                if event.key() != Key::Escape {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                set_bookmark_text_input_active(false);
                oncancel.call(());
            },
            div { class: "flex h-8 min-w-0 items-center gap-2 rounded-md px-2 focus-within:bg-foreground/[0.055]",
                PageIconView {
                    icon: draft().metadata.icon.clone(),
                    url: draft().metadata.url.clone(),
                    img_class: "size-3.5 shrink-0 rounded-sm object-contain".to_string(),
                    icon_class: "size-3.5 shrink-0 text-muted-foreground".to_string(),
                }
                input {
                    id: title_id,
                    r#type: "text",
                    class: "min-w-0 flex-1 bg-transparent text-xs text-foreground outline-none",
                    value: draft().title,
                    placeholder: translate("layout-bookmark"),
                    aria_label: translate("layout-bookmark"),
                    autofocus: true,
                    autocomplete: "off",
                    onmounted: move |_| DomCaret::select_all_in_next_frame(&mounted_id),
                    onfocus: move |_| set_bookmark_text_input_active(true),
                    onblur: move |_| set_bookmark_text_input_active(false),
                    oninput: move |event: FormEvent| draft.write().title = event.value(),
                }
            }
            div { class: "flex h-8 min-w-0 items-center gap-2 rounded-md px-2 focus-within:bg-foreground/[0.055]",
                LineIconView { icon: LineIcon::Globe, class: "size-3.5 shrink-0 text-muted-foreground".to_string() }
                input {
                    r#type: "text",
                    class: "min-w-0 flex-1 bg-transparent font-mono text-[10px] text-foreground outline-none",
                    value: draft().url,
                    placeholder: "URL",
                    aria_label: "URL",
                    autocomplete: "off",
                    onfocus: move |_| set_bookmark_text_input_active(true),
                    onblur: move |_| set_bookmark_text_input_active(false),
                    oninput: move |event: FormEvent| draft.write().url = event.value(),
                }
                button {
                    r#type: "submit",
                    class: "flex size-6 shrink-0 items-center justify-center rounded-full bg-foreground/[0.08] text-foreground transition-colors hover:bg-foreground/[0.13]",
                    aria_label: translate("layout-bookmark"),
                    LineIconView { icon: LineIcon::ArrowUp, class: "size-3".to_string() }
                }
            }
        }
    }
}

pub(super) struct BookmarkContext;

impl BookmarkContext {
    pub(super) fn set_active(active: bool) {
        let _ = send(&BookmarkContextMenuRequest { active });
    }
}

pub(super) struct BookmarkInput;

impl BookmarkInput {
    pub(super) fn set_active(active: bool) {
        set_bookmark_text_input_active(active);
    }
}

fn set_bookmark_text_input_active(active: bool) {
    let _ = send(&BookmarkTextInputRequest { active });
}

#[component]
fn BookmarkEditInput(
    draft: String,
    class: String,
    placeholder: String,
    aria_label: String,
) -> Element {
    let mut finished = use_signal(|| false);
    rsx! {
        input {
            r#type: "text",
            class,
            value: draft,
            placeholder,
            aria_label,
            autofocus: true,
            autocomplete: "off",
            onfocus: move |_| set_bookmark_text_input_active(true),
            oninput: move |event: FormEvent| {
                let _ = send(&BookmarkEditInputRequest {
                    draft: event.value(),
                });
            },
            onkeydown: move |event: KeyboardEvent| match event.key() {
                Key::Enter if !finished() => {
                    event.prevent_default();
                    finished.set(true);
                    set_bookmark_text_input_active(false);
                    let _ = send(&BookmarkEditSubmitRequest);
                }
                Key::Escape if !finished() => {
                    event.prevent_default();
                    finished.set(true);
                    set_bookmark_text_input_active(false);
                    let _ = send(&BookmarkEditCloseRequest);
                }
                _ => {}
            },
            onblur: move |_| {
                set_bookmark_text_input_active(false);
                if !finished() {
                    finished.set(true);
                    let _ = send(&BookmarkEditSubmitRequest);
                }
            },
        }
    }
}

#[component]
pub(super) fn LayoutContextMenu(children: Element) -> Element {
    rsx! {
        ContextMenu {
            attributes: vec![
                dioxus_elements::events::oncontextmenu(move |event: Event<MouseData>| {
                    event.stop_propagation();
                }),
            ],
            on_open_change: BookmarkContext::set_active,
            {children}
        }
    }
}

#[component]
pub(super) fn SideSheetContextMenuContent(children: Element) -> Element {
    rsx! {
        ContextMenuContent { attributes: vec![], {children} }
    }
}

#[component]
fn BookmarkContextMenu(on_open: EventHandler<()>, trigger: Element, menu: Element) -> Element {
    #[cfg(target_os = "macos")]
    {
        let _ = menu;
        return rsx! {
            div {
                role: "button",
                aria_haspopup: "menu",
                user_select: "none",
                oncontextmenu: move |event: Event<MouseData>| {
                    event.prevent_default();
                    event.stop_propagation();
                    on_open.call(());
                },
                {trigger}
            }
        };
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = on_open;
        rsx! {
            LayoutContextMenu {
                ContextMenuTrigger { attributes: vec![], {trigger} }
                {menu}
            }
        }
    }
}
