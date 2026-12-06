use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkEditState, BookmarkMenuEntryRequest, BookmarkMoveRequest, BookmarkOpenRequest,
    BookmarkPinRequest, BookmarkRemoveRequest, BookmarkRenameEditOpenRequest, BookmarkUnpinRequest,
};
use vmux_ui::components::context_menu::ContextMenuItem;
use vmux_ui::components::tree_row::{FileTreeRow, FileTreeRowGroup};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::PageIconView;
use vmux_ui::navigation::NavigationGesture;

use super::drag::{BookmarkDragItem, BookmarkDragState};
use super::{BookmarkContextMenu, BookmarkEditInput, SideSheetContextMenuContent};
use crate::event::BookmarkEntryState;

#[component]
pub(super) fn BookmarkEntry(entry: BookmarkEntryState, edit: BookmarkEditState) -> Element {
    let BookmarkEntryState {
        row,
        depth,
        move_to_root,
        move_targets,
    } = entry;
    let drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let url_open = row.metadata.url.clone();
    let uuid_pin = row.uuid.clone();
    let uuid_remove = row.uuid.clone();
    let uuid_rename = row.uuid.clone();
    let menu_val = use_signal(|| row.uuid.clone());
    let title = if row.metadata.title.is_empty() {
        row.metadata.url.clone()
    } else {
        row.metadata.title.clone()
    };
    let editing = edit.rename.open && !edit.rename.folder && edit.rename.uuid == row.uuid;
    let root_target_count = usize::from(move_to_root);
    let remove_index = 3 + root_target_count + move_targets.len();
    let row_style = format!("margin-left:{}px;", depth.saturating_mul(12));
    let drag_item = BookmarkDragItem::Bookmark {
        uuid: row.uuid.clone(),
    };
    rsx! {
        div { style: "{row_style}",
        if editing {
            div { class: "flex h-9 items-center gap-2 rounded-md border border-transparent px-2",
                PageIconView {
                    icon: row.metadata.icon.clone(),
                    url: row.metadata.url.clone(),
                    img_class: "h-4 w-4 shrink-0 rounded-sm object-contain".to_string(),
                    icon_class: "h-4 w-4 shrink-0 text-muted-foreground".to_string(),
                }
                BookmarkEditInput {
                    draft: edit.rename.draft.clone(),
                    class: "min-w-0 flex-1 bg-transparent text-ui text-foreground outline-none".to_string(),
                    placeholder: String::new(),
                    aria_label: translate("common-rename"),
                }
            }
        } else {
            BookmarkContextMenu {
                on_open: {
                    let uuid = row.uuid.clone();
                    move |_| {
                        let _ = send(&BookmarkMenuEntryRequest { uuid: uuid.clone() });
                    }
                },
                trigger: rsx! {
                    div {
                        "data-bookmark-drag-source": "true",
                        onpointerdown: {
                            let item = drag_item.clone();
                            move |event| BookmarkDragState::begin(drag_state, &event, item.clone())
                        },
                        FileTreeRowGroup {
                            FileTreeRow {
                                path: row.metadata.url.clone(),
                                label: title.clone(),
                                is_dir: false,
                                title: title.clone(),
                                leading: rsx! {
                                    PageIconView {
                                        icon: row.metadata.icon.clone(),
                                        url: row.metadata.url.clone(),
                                        img_class: "h-3.5 w-3.5 shrink-0 rounded-sm object-contain".to_string(),
                                        icon_class: "h-3.5 w-3.5 shrink-0 text-muted-foreground".to_string(),
                                    }
                                },
                                on_activate: {
                                    let u = url_open.clone();
                                    move |event: MouseEvent| {
                                        if BookmarkDragState::blocks_click(drag_state) {
                                            return;
                                        }
                                        let _ = send(&BookmarkOpenRequest {
                                            url: u.clone(),
                                            force_new: false,
                                            open: NavigationGesture::from_mouse(&event).bookmark_target(),
                                        });
                                    }
                                },
                            }
                        }
                    }
                },
                menu: rsx! {
                    SideSheetContextMenuContent {
                    ContextMenuItem {
                        index: 0usize,
                        value: Into::<ReadSignal<String>>::into(menu_val),
                        on_select: { let u = url_open.clone(); move |_: String| { let _ = send(&BookmarkOpenRequest { url: u.clone(), force_new: false, open: None }); } },
                        attributes: vec![],
                        {translate("common-open")}
                    }
                    ContextMenuItem {
                        index: 1usize,
                        value: Into::<ReadSignal<String>>::into(menu_val),
                        on_select: {
                            let name = title.clone();
                            let id = uuid_rename.clone();
                            move |_: String| {
                                let _ = send(&BookmarkRenameEditOpenRequest {
                                    uuid: id.clone(),
                                    folder: false,
                                    draft: name.clone(),
                                });
                            }
                        },
                        attributes: vec![],
                        {translate("common-rename")}
                    }
                    ContextMenuItem {
                        index: 2usize,
                        value: Into::<ReadSignal<String>>::into(menu_val),
                        on_select: {
                            let id = uuid_pin.clone();
                            let pinned = row.pinned;
                            move |_: String| {
                                if pinned {
                                    let _ = send(&BookmarkUnpinRequest { uuid: id.clone() });
                                } else {
                                    let _ = send(&BookmarkPinRequest { uuid: id.clone() });
                                }
                            }
                        },
                        attributes: vec![],
                        {if row.pinned { translate("layout-unpin-page") } else { translate("layout-pin") }}
                    }
                    if move_to_root {
                        ContextMenuItem {
                            index: 3usize,
                            value: Into::<ReadSignal<String>>::into(menu_val),
                            on_select: {
                                let id = row.uuid.clone();
                                move |_: String| {
                                    let _ = send(&BookmarkMoveRequest {
                                        uuid: id.clone(),
                                        folder: None,
                                    });
                                }
                            },
                            attributes: vec![],
                            {translate("layout-move-to-bookmarks")}
                        }
                    }
                    for (index, target) in move_targets.iter().enumerate() {
                        ContextMenuItem {
                            key: "{index}",
                            index: 3usize + root_target_count + index,
                            value: Into::<ReadSignal<String>>::into(menu_val),
                            on_select: {
                                let id = row.uuid.clone();
                                let target_uuid = target.uuid.clone();
                                move |_: String| {
                                    let _ = send(&BookmarkMoveRequest {
                                        uuid: id.clone(),
                                        folder: Some(target_uuid.clone()),
                                    });
                                }
                            },
                            attributes: vec![],
                            {translate_with(
                                "layout-move-to",
                                &[("folder", TranslationValue::String(&target.label))],
                            )}
                        }
                    }
                    ContextMenuItem {
                        index: remove_index,
                        value: Into::<ReadSignal<String>>::into(menu_val),
                        on_select: { let id = uuid_remove.clone(); move |_: String| { let _ = send(&BookmarkRemoveRequest { uuid: id.clone() }); } },
                        attributes: vec![],
                        {translate("common-remove")}
                    }
                    }
                },
            }
        }
        }
    }
}
