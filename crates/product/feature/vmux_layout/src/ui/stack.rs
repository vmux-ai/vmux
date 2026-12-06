use dioxus::prelude::*;
use vmux_api::PageIcon;
use vmux_api::bookmark::{BookmarkAddRequest, BookmarkPinUrlRequest};
use vmux_ecs::PageMetadata;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::browser::ExternalBrowserMenuItem;
use vmux_ui::components::context_menu::{ContextMenuItem, ContextMenuTrigger};
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView, PageIconView};

use super::bookmark::{
    BookmarkDragItem, BookmarkDragState, LayoutContextMenu, SideSheetContextMenuContent,
};
use super::state::LayoutUi;
use crate::event::StackNode;

#[component]
pub(super) fn SideSheetStackRow(stack: StackNode, pane_id: u64) -> Element {
    let drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let layout = LayoutUi::current();
    let folders = layout.use_selector(|state| state.bookmarks.folders.clone())();
    let is_active = stack.is_active;
    let stack_id = stack.id;
    let mut hovered = use_signal(|| false);
    let menu_val = use_signal(|| stack.url.clone());
    let metadata = PageMetadata {
        title: stack.title.clone(),
        url: stack.url.clone(),
        icon: stack.icon.clone(),
        bg_color: stack.bg_color.clone(),
    };
    let drag_item = BookmarkDragItem::Page {
        metadata: metadata.clone(),
    };
    let bookmark_metadata = metadata.clone();
    let pin_metadata = metadata;
    let pin_index = 1 + folders.len();
    let display_title = StackDisplayTitle(&stack).resolve();
    let close_title = translate("layout-close-stack");

    let title_class = if is_active {
        format!(
            "min-w-0 flex-1 {} text-ui font-medium text-foreground",
            StackTitle::truncate_class(&display_title)
        )
    } else {
        format!(
            "min-w-0 flex-1 {} text-ui",
            StackTitle::truncate_class(&display_title)
        )
    };

    rsx! {
        LayoutContextMenu {
            ContextMenuTrigger {
                attributes: vec![],
                div {
                    "data-bookmark-drag-source": "true",
                    onpointerdown: {
                        let item = drag_item.clone();
                        move |event| BookmarkDragState::begin(drag_state, &event, item.clone())
                    },
                    id: "sidesheet-stack-{pane_id}-{stack_id}",
                    "data-vmux-stack-row": "{stack_id}",
                    aria_current: if is_active { "page" } else { "false" },
                    class: if is_active {
                        "flex h-9 cursor-default items-center gap-2 rounded-md bg-foreground/[0.09] px-2 transition-colors @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                    } else {
                        "flex h-9 cursor-pointer items-center gap-2 rounded-md px-2 text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                    },
                    onmouseenter: move |_| hovered.set(true),
                    onmouseleave: move |_| hovered.set(false),
                    onclick: move |event| {
                        if BookmarkDragState::blocks_click(drag_state) {
                            event.prevent_default();
                            event.stop_propagation();
                            return;
                        }
                        layout.select_stack(pane_id, stack_id);
                    },
                    div { class: "flex size-6 shrink-0 items-center justify-center",
                        StackIcon { icon: stack.icon.clone(), url: stack.url.clone(), title: stack.title.clone(), loading: stack.is_loading }
                    }
                    span { class: "{title_class}", title: "{display_title}", "{display_title}" }
                    button {
                        r#type: "button",
                        aria_label: "{close_title}",
                        title: "{close_title}",
                        class: if hovered() {
                            "ml-auto flex h-6 w-6 cursor-pointer shrink-0 items-center justify-center rounded-sm opacity-100 transition-opacity focus-visible:opacity-100 hover:bg-foreground/10"
                        } else {
                            "ml-auto flex h-6 w-6 cursor-pointer shrink-0 items-center justify-center rounded-sm opacity-0 transition-opacity focus-visible:opacity-100 hover:bg-foreground/10"
                        },
                        onmousedown: move |evt| {
                            evt.prevent_default();
                            evt.stop_propagation();
                        },
                        onpointerdown: move |evt| {
                            evt.prevent_default();
                            evt.stop_propagation();
                        },
                        onclick: move |evt| {
                            evt.prevent_default();
                            evt.stop_propagation();
                            let _ = send(&crate::event::SideSheetStackCloseRequest {
                                pane_id,
                                stack_id,
                            });
                        },
                        LineIconView { icon: LineIcon::X, class: "h-3 w-3 pointer-events-none".to_string() }
                    }
                }
            }
            SideSheetContextMenuContent {
                ContextMenuItem {
                    index: 0usize,
                    value: Into::<ReadSignal<String>>::into(menu_val),
                    on_select: move |_: String| {
                        let _ = send(&BookmarkAddRequest {
                            metadata: bookmark_metadata.clone(),
                            folder: None,
                        });
                    },
                    attributes: vec![],
                    {translate("layout-bookmark")}
                }
                for (index, folder) in folders.iter().enumerate() {
                    ContextMenuItem {
                        key: "{folder.uuid}",
                        index: 1usize + index,
                        value: Into::<ReadSignal<String>>::into(menu_val),
                        on_select: {
                            let metadata = PageMetadata {
                                title: stack.title.clone(),
                                url: stack.url.clone(),
                                icon: stack.icon.clone(),
                                bg_color: stack.bg_color.clone(),
                            };
                            let folder_uuid = folder.uuid.clone();
                            move |_: String| {
                                let _ = send(&BookmarkAddRequest {
                                    metadata: metadata.clone(),
                                    folder: Some(folder_uuid.clone()),
                                });
                            }
                        },
                        attributes: vec![],
                    {translate_with(
                        "layout-bookmark-in",
                        &[("folder", TranslationValue::String(&folder.label))],
                    )}
                    }
                }
                ContextMenuItem {
                    index: pin_index,
                    value: Into::<ReadSignal<String>>::into(menu_val),
                    on_select: move |_: String| {
                        let _ = send(&BookmarkPinUrlRequest {
                            metadata: pin_metadata.clone(),
                        });
                    },
                    attributes: vec![],
                    {translate("layout-pin")}
                }
                ExternalBrowserMenuItem { url: stack.url.clone(), index: pin_index + 1 }
            }
        }
    }
}

#[component]
pub(super) fn NewStackRow(pane_id: u64) -> Element {
    rsx! {
        SheetNewButton {
            label: translate("layout-new-stack"),
            icon: rsx! {
                LineIconView { icon: LineIcon::Plus, class: "h-4 w-4 shrink-0".to_string() }
            },
            onclick: move |_| {
                let _ = send(&crate::event::SideSheetStackCreateRequest { pane_id });
            },
        }
    }
}

#[component]
pub(super) fn StackIcon(
    icon: PageIcon,
    url: String,
    title: String,
    #[props(default)] loading: bool,
) -> Element {
    if loading {
        return rsx! { vmux_ui::components::progress::LoadingIcon {} };
    }
    if let Some(vmux_session::Route::Session(id)) = vmux_session::Route::parse(&url) {
        return rsx! {
            IdentityOrb { seed: id.0, alt: title, class: "size-4 shrink-0".to_string() }
        };
    }
    if title == "New Stack" && url.is_empty() {
        return rsx! {
            LineIconView { icon: LineIcon::Plus, class: "h-4 w-4 shrink-0 text-muted-foreground".to_string() }
        };
    }
    rsx! {
        PageIconView {
            icon,
            url,
            img_class: "h-4 w-4 shrink-0 rounded-sm object-contain".to_string(),
            icon_class: "h-4 w-4 shrink-0 text-muted-foreground".to_string(),
        }
    }
}

pub(super) struct StackTitle;

impl StackTitle {
    pub(super) fn truncate_class(title: &str) -> &'static str {
        if !title.contains(' ') && title.contains('/') {
            "truncate-fade-start"
        } else {
            "truncate-fade"
        }
    }
}

#[derive(Clone, Copy)]
struct StackDisplayTitle<'a>(&'a StackNode);

impl StackDisplayTitle<'_> {
    fn resolve(self) -> String {
        let title = self.localized();
        if !title.trim().is_empty() {
            return title;
        }
        if let Some(host) = vmux_ui::favicon::FaviconSource::host(&self.0.url) {
            return host.to_string();
        }
        if self.0.is_loading {
            return translate("layout-loading");
        }
        if self.0.url.is_empty() {
            return translate("layout-new-stack");
        }
        self.0.url.clone()
    }

    fn localized(self) -> String {
        if let Some(route) = vmux_api::VmuxRoute::parse(&self.0.url) {
            if route.is_host("start") && route.is_root() {
                return translate("start-title");
            }
            if route.is_host("settings") && route.is_root() {
                return translate("settings-title");
            }
        }
        if self.0.url.is_empty() && self.0.title == "New Stack" {
            return translate("layout-new-stack");
        }
        self.0.title.clone()
    }
}

#[component]
fn SheetNewButton(label: String, icon: Element, onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "group flex h-9 w-full cursor-pointer items-center gap-2 px-2 text-left text-muted-foreground transition-colors hover:bg-foreground/[0.07] hover:text-foreground @max-[12rem]:gap-1.5 @max-[12rem]:px-1",
            onclick: move |e| onclick.call(e),
            {icon}
            span { class: "min-w-0 flex-1 truncate text-ui font-medium", "{label}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StackTitle;

    #[test]
    fn truncate_class_uses_start_fade_only_for_path_like_titles() {
        assert_eq!(
            StackTitle::truncate_class("crates/product/feature/vmux_layout/src/ui/stack.rs"),
            "truncate-fade-start"
        );
        assert_eq!(
            StackTitle::truncate_class(
                "Inspect website/src/features.rs and summarize how the layout works"
            ),
            "truncate-fade"
        );
        assert_eq!(
            StackTitle::truncate_class("Layout showcase summary"),
            "truncate-fade"
        );
    }
}
