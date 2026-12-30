use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkAddRequest, BookmarkEditState, BookmarkFolderEditOpenRequest,
    BookmarkFolderMoveRequest, BookmarkFolderRemoveRequest, BookmarkFolderToggleRequest,
    BookmarkMenuFolderRequest, BookmarkRenameEditOpenRequest,
};
use vmux_ecs::PageMetadata;
use vmux_ui::components::context_menu::ContextMenuItem;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use super::drag::{BookmarkDragItem, BookmarkDragState, BookmarkDragTarget};
use super::{BookmarkContextMenu, BookmarkEditInput, SideSheetContextMenuContent};
use crate::event::BookmarkFolderState;

#[component]
pub(super) fn BookmarkFolder(
    folder: BookmarkFolderState,
    active_page: Option<PageMetadata>,
    edit: BookmarkEditState,
) -> Element {
    let mut drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let uuid = folder.uuid.clone();
    let collapsed = folder.collapsed;
    let editing = edit.rename.open && edit.rename.folder && edit.rename.uuid == uuid;
    let creating_child = edit.create.open && edit.create.parent.as_deref() == Some(uuid.as_str());
    let new_folder_uuid = uuid.clone();
    let root_target_count = usize::from(folder.move_to_root);
    let remove_index = 4 + root_target_count + folder.move_targets.len();
    let drop_target = BookmarkDragTarget::Folder(uuid.clone());
    let leave_target = drop_target.clone();
    let folder_targeted =
        drag_state().is_some_and(|drag| drag.active && drag.target.as_ref() == Some(&drop_target));
    let drag_item = BookmarkDragItem::Folder { uuid: uuid.clone() };
    let row_style = format!("margin-left:{}px;", folder.depth.saturating_mul(14));
    let chevron_class = if collapsed {
        "h-4 w-4 shrink-0 rotate-0 text-muted-foreground transition-transform duration-200 ease-out"
    } else {
        "h-4 w-4 shrink-0 rotate-90 text-muted-foreground transition-transform duration-200 ease-out"
    };

    rsx! {
        div {
            "data-bookmark-drop": "{uuid}",
            class: "flex flex-col",
            style: "{row_style}",
            onpointerenter: move |_| {
                if let Some(mut drag) = drag_state()
                    && drag.target.as_ref() != Some(&drop_target)
                {
                    drag.target = Some(drop_target.clone());
                    drag_state.set(Some(drag));
                }
            },
            onpointerleave: move |_| {
                if let Some(mut drag) = drag_state()
                    && drag.target.as_ref() == Some(&leave_target)
                {
                    drag.target = None;
                    drag_state.set(Some(drag));
                }
            },
            if editing {
                div { class: "flex h-9 items-center gap-2 rounded-md px-2 @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
                    div { class: "flex size-6 shrink-0 items-center justify-center",
                        LineIconView {
                            icon: LineIcon::ChevronRight,
                            class: chevron_class.to_string(),
                        }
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
                            title: "{folder.name}",
                            class: if folder_targeted {
                                "flex h-9 cursor-pointer items-center gap-2 rounded-md bg-foreground/[0.09] px-2 text-foreground ring-1 ring-inset ring-ring transition-colors @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                            } else {
                                "flex h-9 cursor-pointer items-center gap-2 rounded-md px-2 text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                            },
                            onpointerdown: {
                                let item = drag_item.clone();
                                move |event: Event<PointerData>| {
                                    if event.trigger_button() != Some(MouseButton::Primary) {
                                        return;
                                    }
                                    event.prevent_default();
                                    let coordinates = event.client_coordinates();
                                    drag_state.set(Some(BookmarkDragState::from((
                                        item.clone(),
                                        coordinates.x,
                                        coordinates.y,
                                    ))));
                                }
                            },
                            onclick: {
                                let id = uuid.clone();
                                move |_| {
                                    if drag_state().is_some_and(|drag| drag.active) {
                                        return;
                                    }
                                    let _ = send(&BookmarkFolderToggleRequest {
                                        uuid: id.clone(),
                                    });
                                }
                            },
                            div { class: "flex size-6 shrink-0 items-center justify-center",
                                LineIconView {
                                    icon: LineIcon::ChevronRight,
                                    class: chevron_class.to_string(),
                                }
                            }
                            span { class: "min-w-0 flex-1 truncate-fade text-ui font-medium text-foreground",
                                "{folder.name}"
                            }
                            if folder.child_count > 0 {
                                span { class: "shrink-0 text-[11px] tabular-nums text-muted-foreground/70",
                                    "{folder.child_count}"
                                }
                            }
                        }
                    },
                    menu: rsx! {
                        SideSheetContextMenuContent {
                        ContextMenuItem {
                            index: 0usize,
                            on_select: { let id = uuid.clone(); move |_: String| { let _ = send(&BookmarkFolderToggleRequest { uuid: id.clone() }); } },
                            {if collapsed { translate("common-expand") } else { translate("common-collapse") }}
                        }
                        ContextMenuItem {
                            index: 1usize,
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
                            {translate("layout-bookmark-current-page")}
                        }
                        ContextMenuItem {
                            index: 2usize,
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
                            {translate("layout-new-folder")}
                        }
                        ContextMenuItem {
                            index: 3usize,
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
                            {translate("layout-rename-folder")}
                        }
                        if folder.move_to_root {
                            ContextMenuItem {
                                index: 4usize,
                                on_select: {
                                    let id = uuid.clone();
                                    move |_: String| {
                                        let _ = send(&BookmarkFolderMoveRequest {
                                            uuid: id.clone(),
                                            parent: None,
                                        });
                                    }
                                },
                                {translate("layout-move-to-bookmarks")}
                            }
                        }
                        for (index, target) in folder.move_targets.iter().enumerate() {
                            ContextMenuItem {
                                key: "{index}",
                                index: 4usize + root_target_count + index,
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
                                {translate_with(
                                    "layout-move-to",
                                    &[("folder", TranslationValue::String(&target.label))],
                                )}
                            }
                        }
                        ContextMenuItem {
                            index: remove_index,
                            on_select: { let id = uuid.clone(); move |_: String| { let _ = send(&BookmarkFolderRemoveRequest { uuid: id.clone() }); } },
                            {translate("layout-remove-folder")}
                        }
                        }
                    },
                }
            }
            if creating_child {
                div { class: "ml-3 flex h-9 items-center gap-2 rounded-md border border-transparent px-2",
                    LineIconView { icon: LineIcon::Folder, class: "h-4 w-4 shrink-0 text-muted-foreground" }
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
