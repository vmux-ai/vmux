use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkMenuPinRequest, BookmarkOpenRequest, BookmarkRemoveRequest, BookmarkRow,
    BookmarkUnpinRequest,
};
use vmux_ui::components::context_menu::ContextMenuItem;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::PageIconView;
use vmux_ui::navigation::NavigationGesture;

use super::drag::{
    BookmarkDragItem, BookmarkDragState, BookmarkDragTarget, PinDragVisual, bookmark_drop_targeted,
    clear_bookmark_drop_target, set_bookmark_drop_target,
};
use super::{BookmarkContextMenu, SideSheetContextMenuContent};

#[component]
pub(super) fn PinTile(row: BookmarkRow, index: usize, active: bool) -> Element {
    let drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let url_open = row.metadata.url.clone();
    let uuid_unpin = row.uuid.clone();
    let menu_val = use_signal(|| row.uuid.clone());
    let drop_target = BookmarkDragTarget::Pin {
        uuid: row.uuid.clone(),
        index,
    };
    let leave_target = drop_target.clone();
    let targeted = bookmark_drop_targeted(drag_state, &drop_target);
    let visual = PinDragVisual::resolve(drag_state().as_ref(), &row.uuid, index);
    let drag_item = BookmarkDragItem::Pin {
        uuid: row.uuid.clone(),
        source_index: index,
    };
    rsx! {
        div {
            class: "relative aspect-square w-full max-w-10 justify-self-center",
            onpointerenter: move |_| set_bookmark_drop_target(drag_state, drop_target.clone()),
            onpointerleave: move |_| clear_bookmark_drop_target(drag_state, &leave_target),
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
                            move |event| BookmarkDragState::begin(drag_state, &event, item.clone())
                        },
                        style: "{visual.style()}",
                        class: if visual.dragging {
                            "absolute inset-0 flex cursor-grabbing select-none items-center justify-center rounded-md bg-foreground/[0.10]"
                        } else if active {
                            "absolute inset-0 flex cursor-pointer select-none items-center justify-center rounded-md bg-foreground/[0.09] text-foreground transition-colors"
                        } else {
                            "absolute inset-0 flex cursor-pointer select-none items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground"
                        },
                        onclick: {
                            let u = url_open.clone();
                            move |event| {
                                if BookmarkDragState::blocks_click(drag_state) {
                                    event.prevent_default();
                                    event.stop_propagation();
                                    return;
                                }
                                let _ = send(&BookmarkOpenRequest {
                                    url: u.clone(),
                                    force_new: false,
                                    open: NavigationGesture::from_mouse(&event).bookmark_target(),
                                });
                            }
                        },
                        title: "{row.metadata.title}",
                        PageIconView {
                            icon: row.metadata.icon.clone(),
                            url: row.metadata.url.clone(),
                            img_class: "pointer-events-none h-5 w-5 shrink-0 rounded-sm object-contain".to_string(),
                            icon_class: "pointer-events-none h-5 w-5 shrink-0 text-muted-foreground".to_string(),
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
                            on_select: { let id = uuid_unpin.clone(); move |_: String| { let _ = send(&BookmarkUnpinRequest { uuid: id.clone() }); } },
                            attributes: vec![],
                            {translate("layout-unpin-page")}
                        }
                        if row.bookmarked {
                            ContextMenuItem {
                                index: 2usize,
                                value: Into::<ReadSignal<String>>::into(menu_val),
                                on_select: { let id = row.uuid.clone(); move |_: String| { let _ = send(&BookmarkRemoveRequest { uuid: id.clone() }); } },
                                attributes: vec![],
                                {translate("layout-remove-bookmark")}
                            }
                        }
                    }
                },
            }
        }
    }
}
