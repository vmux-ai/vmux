use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest, BookmarkEditState, BookmarkFolderEditOpenRequest,
    BookmarkFolderMoveRequest, BookmarkFolderRemoveRequest, BookmarkFolderToggleRequest,
    BookmarkMenuFolderRequest, BookmarkRenameEditOpenRequest,
};
use vmux_ecs::PageMetadata;
use vmux_ui::components::context_menu::ContextMenuItem;
use vmux_ui::components::icon::Icon;
use vmux_ui::components::tree_row::{FileTreeRow, FileTreeRowGroup};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::drag::{
    BookmarkDragItem, BookmarkDragState, BookmarkDragTarget, bookmark_drop_targeted,
    clear_bookmark_drop_target, set_bookmark_drop_target,
};
use super::{BookmarkContextMenu, BookmarkEditInput, SideSheetContextMenuContent};
use crate::event::BookmarkFolderState;

#[component]
pub(super) fn BookmarkFolder(
    folder: BookmarkFolderState,
    active_page: Option<PageMetadata>,
    edit: BookmarkEditState,
) -> Element {
    let drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let uuid = folder.uuid.clone();
    let collapsed = folder.collapsed;
    let editing = edit.rename.open && edit.rename.folder && edit.rename.uuid == uuid;
    let creating_child = edit.create.open && edit.create.parent.as_deref() == Some(uuid.as_str());
    let menu_val = use_signal(|| folder.uuid.clone());
    let new_folder_uuid = uuid.clone();
    let root_target_count = usize::from(folder.move_to_root);
    let remove_index = 4 + root_target_count + folder.move_targets.len();
    let drop_target = BookmarkDragTarget::Folder(uuid.clone());
    let leave_target = drop_target.clone();
    let folder_targeted = bookmark_drop_targeted(drag_state, &drop_target);
    let drag_item = BookmarkDragItem::Folder { uuid: uuid.clone() };
    let row_style = format!("margin-left:{}px;", folder.depth.saturating_mul(12));

    rsx! {
        div {
            "data-bookmark-drop": "{uuid}",
            class: "flex flex-col",
            style: "{row_style}",
            onpointerenter: move |_| set_bookmark_drop_target(drag_state, drop_target.clone()),
            onpointerleave: move |_| clear_bookmark_drop_target(drag_state, &leave_target),
            if editing {
                div { class: "flex h-9 items-center gap-2 rounded-md border border-transparent px-2",
                    Icon {
                        class: if collapsed {
                            "h-4 w-4 shrink-0 rotate-0 text-muted-foreground transition-transform duration-200 ease-out"
                        } else {
                            "h-4 w-4 shrink-0 rotate-90 text-muted-foreground transition-transform duration-200 ease-out"
                        },
                        path { d: "m9 18 6-6-6-6" }
                    }
                    BookmarkEditInput {
                        draft: edit.rename.draft.clone(),
                        class: "min-w-0 flex-1 bg-transparent text-ui font-medium text-foreground outline-none".to_string(),
                        placeholder: translate("layout-folder-name"),
                        aria_label: translate("layout-folder-name"),
                    }
                }
            } else {
                BookmarkContextMenu {
                    on_open: {
                        let uuid = folder.uuid.clone();
                        let active_page = active_page.clone();
                        move |_| {
                            let _ = send(&BookmarkMenuFolderRequest {
                                uuid: uuid.clone(),
                                active_page: active_page.clone(),
                            });
                        }
                    },
                    trigger: rsx! {
                        div {
                            "data-bookmark-drag-source": "true",
                            class: if folder_targeted { "rounded-md ring-2 ring-ring" } else { "rounded-md" },
                            onpointerdown: {
                                let item = drag_item.clone();
                                move |event| BookmarkDragState::begin(drag_state, &event, item.clone())
                            },
                            FileTreeRowGroup {
                                FileTreeRow {
                                    path: uuid.clone(),
                                    label: folder.name.clone(),
                                    is_dir: true,
                                    expanded: !collapsed,
                                    emphasis: true,
                                    title: folder.name.clone(),
                                    on_activate: {
                                        let id = uuid.clone();
                                        move |_| {
                                            if BookmarkDragState::blocks_click(drag_state) {
                                                return;
                                            }
                                            let _ = send(&BookmarkFolderToggleRequest {
                                                uuid: id.clone(),
                                            });
                                        }
                                    },
                                    trailing: rsx! {
                                        if folder.child_count > 0 {
                                            span { class: "shrink-0 text-[10px] tabular-nums text-muted-foreground/70",
                                                "{folder.child_count}"
                                            }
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
                            on_select: { let id = uuid.clone(); move |_: String| { let _ = send(&BookmarkFolderToggleRequest { uuid: id.clone() }); } },
                            attributes: vec![],
                            {if collapsed { translate("common-expand") } else { translate("common-collapse") }}
                        }
                        ContextMenuItem {
                            index: 1usize,
                            value: Into::<ReadSignal<String>>::into(menu_val),
                            disabled: active_page.is_none(),
                            on_select: {
                                let id = uuid.clone();
                                let page = active_page.clone();
                                move |_: String| {
                                    if let Some(page) = page.clone() {
                                        let _ = send(&BookmarkAddRequest {
                                            metadata: PageMetadata {
                                                title: page.title,
                                                url: page.url,
                                                icon: page.icon,
                                                bg_color: page.bg_color,
                                            },
                                            folder: Some(id.clone()),
                                        });
                                    }
                                }
                            },
                            attributes: vec![],
                            {translate("layout-bookmark-current-page")}
                        }
                        ContextMenuItem {
                            index: 2usize,
                            value: Into::<ReadSignal<String>>::into(menu_val),
                            on_select: move |_: String| {
                                if collapsed {
                                    let _ = send(&BookmarkFolderToggleRequest {
                                        uuid: new_folder_uuid.clone(),
                                    });
                                }
                                let _ = send(&BookmarkFolderEditOpenRequest {
                                    parent: Some(new_folder_uuid.clone()),
                                    draft: translate("layout-new-folder"),
                                });
                            },
                            attributes: vec![],
                            {translate("layout-new-folder")}
                        }
                        ContextMenuItem {
                            index: 3usize,
                            value: Into::<ReadSignal<String>>::into(menu_val),
                            on_select: {
                                let name = folder.name.clone();
                                let id = uuid.clone();
                                move |_: String| {
                                    let _ = send(&BookmarkRenameEditOpenRequest {
                                        uuid: id.clone(),
                                        folder: true,
                                        draft: name.clone(),
                                    });
                                }
                            },
                            attributes: vec![],
                            {translate("layout-rename-folder")}
                        }
                        if folder.move_to_root {
                            ContextMenuItem {
                                index: 4usize,
                                value: Into::<ReadSignal<String>>::into(menu_val),
                                on_select: {
                                    let id = uuid.clone();
                                    move |_: String| {
                                        let _ = send(&BookmarkFolderMoveRequest {
                                            uuid: id.clone(),
                                            parent: None,
                                        });
                                    }
                                },
                                attributes: vec![],
                                {translate("layout-move-to-bookmarks")}
                            }
                        }
                        for (index, target) in folder.move_targets.iter().enumerate() {
                            ContextMenuItem {
                                key: "{index}",
                                index: 4usize + root_target_count + index,
                                value: Into::<ReadSignal<String>>::into(menu_val),
                                on_select: {
                                    let id = uuid.clone();
                                    let target_uuid = target.uuid.clone();
                                    move |_: String| {
                                        let _ = send(&BookmarkFolderMoveRequest {
                                            uuid: id.clone(),
                                            parent: Some(target_uuid.clone()),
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
                            on_select: { let id = uuid.clone(); move |_: String| { let _ = send(&BookmarkFolderRemoveRequest { uuid: id.clone() }); } },
                            attributes: vec![],
                            {translate("layout-remove-folder")}
                        }
                        }
                    },
                }
            }
            if creating_child {
                div { class: "ml-3 flex h-9 items-center gap-2 rounded-md border border-transparent px-2",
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
            if !collapsed && folder.child_count == 0 {
                div { class: "ml-3 px-2 py-1.5 text-ui-xs text-muted-foreground", {translate("layout-empty-folder")} }
            }
        }
    }
}
