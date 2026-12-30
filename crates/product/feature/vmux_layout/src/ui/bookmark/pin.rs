use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkMenuPinRequest, BookmarkOpenRequest, BookmarkRemoveRequest, BookmarkRow,
    BookmarkUnpinRequest,
};
use vmux_api::open_target::OpenTarget;
use vmux_ui::components::context_menu::ContextMenuItem;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::PageIconView;
use vmux_ui::navigation::NavigationGesture;

use super::drag::{BookmarkDragItem, BookmarkDragState, BookmarkDragTarget, PinDragVisual};
use super::{BookmarkContextMenu, SideSheetContextMenuContent};

#[component]
pub(super) fn PinTile(row: BookmarkRow, index: usize, active: bool) -> Element {
    let mut drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let url_open = row.metadata.url.clone();
    let uuid_unpin = row.uuid.clone();
    let drop_target = BookmarkDragTarget::Pin {
        uuid: row.uuid.clone(),
        index,
    };
    let leave_target = drop_target.clone();
    let targeted =
        drag_state().is_some_and(|drag| drag.active && drag.target.as_ref() == Some(&drop_target));
    let visual = PinDragVisual::from((drag_state().as_ref(), row.uuid.as_str(), index));
    let drag_item = BookmarkDragItem::Pin {
        uuid: row.uuid.clone(),
        source_index: index,
    };
    rsx! {
        div {
            class: "relative h-9 w-9",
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
            if targeted {
                div { class: "pointer-events-none absolute inset-0 z-10 rounded-md ring-2 ring-primary/70" }
            }
            BookmarkContextMenu {
                on_open: {
                    let uuid = row.uuid.clone();
                    move |_| {
                        let _ = send(&BookmarkMenuPinRequest { uuid: uuid.clone() });
                    }
                },
                trigger: rsx! {
                    div {
                        "data-bookmark-drag-source": "true",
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
                        style: "{visual}",
                        class: if visual.dragging {
                            "absolute inset-0 flex cursor-grabbing select-none items-center justify-center rounded-md bg-card shadow-sm ring-1 ring-inset ring-border"
                        } else if active {
                            "absolute inset-0 flex cursor-pointer select-none items-center justify-center rounded-md bg-card text-foreground shadow-xs ring-1 ring-inset ring-border-subtle transition-colors"
                        } else {
                            "absolute inset-0 flex cursor-pointer select-none items-center justify-center rounded-md bg-transparent text-muted-foreground transition-colors hover:bg-card/65 hover:text-foreground"
                        },
                        onclick: {
                            let u = url_open.clone();
                            move |event| {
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
                        title: "{row.metadata.title}",
                        PageIconView {
                            icon: row.metadata.icon.clone(),
                            url: row.metadata.url.clone(),
                            img_class: "pointer-events-none h-4 w-4 shrink-0 rounded-sm object-contain".to_string(),
                            icon_class: "pointer-events-none h-4 w-4 shrink-0 text-muted-foreground".to_string(),
                            app_scheme: Some("vmux".to_string()),
                        }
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
                            on_select: { let id = uuid_unpin.clone(); move |_: String| { let _ = send(&BookmarkUnpinRequest { uuid: id.clone() }); } },
                            {translate("layout-unpin-page")}
                        }
                        if row.bookmarked {
                            ContextMenuItem {
                                index: 2usize,
                                on_select: { let id = row.uuid.clone(); move |_: String| { let _ = send(&BookmarkRemoveRequest { uuid: id.clone() }); } },
                                {translate("layout-remove-bookmark")}
                            }
                        }
                    }
                },
            }
        }
    }
}
