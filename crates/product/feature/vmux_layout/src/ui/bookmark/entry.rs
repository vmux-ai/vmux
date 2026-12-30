use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkEditState, BookmarkMenuEntryRequest, BookmarkMoveRequest, BookmarkOpenRequest,
    BookmarkPinRequest, BookmarkRemoveRequest, BookmarkRenameEditOpenRequest, BookmarkUnpinRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_ui::components::context_menu::ContextMenuItem;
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
    let mut drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let url_open = row.metadata.url.clone();
    let uuid_pin = row.uuid.clone();
    let uuid_remove = row.uuid.clone();
    let uuid_rename = row.uuid.clone();
    let title = if row.metadata.title.is_empty() {
        row.metadata.url.clone()
    } else {
        row.metadata.title.clone()
    };
    let editing = edit.rename.open && !edit.rename.folder && edit.rename.uuid == row.uuid;
    let root_target_count = usize::from(move_to_root);
    let remove_index = 3 + root_target_count + move_targets.len();
    let row_style = format!("margin-left:{}px;", depth.saturating_mul(14));
    let title_class = "min-w-0 flex-1 truncate whitespace-nowrap text-ui";
    let drag_item = BookmarkDragItem::Bookmark {
        uuid: row.uuid.clone(),
    };
    rsx! {
        div { class: "min-w-0 overflow-hidden", style: "{row_style}",
        if editing {
            div { class: "flex h-9 min-w-0 items-center gap-2 rounded-md px-2 @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
                div { class: "flex size-6 shrink-0 items-center justify-center",
                    PageIconView {
                        icon: row.metadata.icon.clone(),
                        url: row.metadata.url.clone(),
                        img_class: "h-4 w-4 shrink-0 rounded-sm object-contain".to_string(),
                        icon_class: "h-4 w-4 shrink-0 text-muted-foreground".to_string(),
                        app_scheme: Some("vmux".to_string()),
                    }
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
                        class: "flex h-9 min-w-0 cursor-pointer items-center gap-2 rounded-md px-2 text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
                        title: "{title}",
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
                            let u = url_open.clone();
                            move |event: MouseEvent| {
                                if drag_state().is_some_and(|drag| drag.active) {
                                    event.prevent_default();
                                    event.stop_propagation();
                                    return;
                                }
                                let _ = send(&BookmarkOpenRequest {
                                    url: u.clone(),
                                    force_new: false,
                                    open: Option::<OpenTarget>::from(NavigationGesture::from_mouse(
                                        &event,
                                    )),
                                });
                            }
                        },
                        div { class: "flex size-6 shrink-0 items-center justify-center",
                            PageIconView {
                                icon: row.metadata.icon.clone(),
                                url: row.metadata.url.clone(),
                                img_class: "h-4 w-4 shrink-0 rounded-sm object-contain".to_string(),
                                icon_class: "h-4 w-4 shrink-0 text-muted-foreground".to_string(),
                                app_scheme: Some("vmux".to_string()),
                            }
                        }
                        span { class: "{title_class}", "{title}" }
                    }
                },
                menu: rsx! {
                    SideSheetContextMenuContent {
                    ContextMenuItem {
                        index: 0usize,
                        on_select: { let u = url_open.clone(); move |_: String| { let _ = send(&BookmarkOpenRequest { url: u.clone(), force_new: false, open: None }); } },
                        {translate("common-open")}
                    }
                    ContextMenuItem {
                        index: 1usize,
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
                        {translate("common-rename")}
                    }
                    ContextMenuItem {
                        index: 2usize,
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
                        {if row.pinned { translate("layout-unpin-page") } else { translate("layout-pin") }}
                    }
                    if move_to_root {
                        ContextMenuItem {
                            index: 3usize,
                            on_select: {
                                let id = row.uuid.clone();
                                move |_: String| {
                                    let _ = send(&BookmarkMoveRequest {
                                        uuid: id.clone(),
                                        folder: None,
                                    });
                                }
                            },
                            {translate("layout-move-to-bookmarks")}
                        }
                    }
                    for (index, target) in move_targets.iter().enumerate() {
                        ContextMenuItem {
                            key: "{index}",
                            index: 3usize + root_target_count + index,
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
                            {translate_with(
                                "layout-move-to",
                                &[("folder", TranslationValue::String(&target.label))],
                            )}
                        }
                    }
                    ContextMenuItem {
                        index: remove_index,
                        on_select: { let id = uuid_remove.clone(); move |_: String| { let _ = send(&BookmarkRemoveRequest { uuid: id.clone() }); } },
                        {translate("common-remove")}
                    }
                    }
                },
            }
        }
        }
    }
}
