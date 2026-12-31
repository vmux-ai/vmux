use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::PageIcon;
use vmux_api::bookmark::{BookmarkAddRequest, BookmarkPinUrlRequest};
use vmux_api::session::SessionRoute;
use vmux_ecs::PageMetadata;
use vmux_ui::components::avatar::IdentityOrb;
use vmux_ui::components::browser::ExternalBrowserMenuItem;
use vmux_ui::components::context_menu::{ContextMenuItem, ContextMenuTrigger};
use vmux_ui::components::progress::LoadingIcon;
use vmux_ui::favicon::FaviconUrl;
use vmux_ui::hooks::{OptimisticMap, send, use_ui_selector};
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView, PageIconView};

use super::bookmark::{
    BookmarkDragItem, BookmarkDragState, LayoutContextMenu, SideSheetContextMenuContent,
};
use super::state::LayoutUi;
use crate::event::StackNode;

#[component]
pub(super) fn SideSheetStackRow(stack: StackNode, pane_id: u64) -> Element {
    let mut drag_state: Signal<Option<BookmarkDragState>> = use_context();
    let layout = use_context::<LayoutUi>();
    let folders = use_ui_selector(layout.binding, |state| state.bookmarks.folders.clone())();
    let is_active = stack.is_active;
    let stack_id = stack.id;
    let mut hovered = use_signal(|| false);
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
    let display_title = StackDisplayTitle::from(&stack).0;
    let close_title = translate("layout-close-stack");

    let title_class = if is_active {
        format!(
            "min-w-0 flex-1 {} text-ui font-medium text-foreground",
            StackTitle::from(display_title.as_str()).0
        )
    } else {
        format!(
            "min-w-0 flex-1 {} text-ui",
            StackTitle::from(display_title.as_str()).0
        )
    };

    rsx! {
        LayoutContextMenu {
            ContextMenuTrigger {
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
                    id: "sidesheet-stack-{pane_id}-{stack_id}",
                    "data-vmux-stack-row": "{stack_id}",
                    aria_current: if is_active { "page" } else { "false" },
                    class: if is_active {
                        "flex h-9 cursor-default items-center gap-2 rounded-md bg-card px-2 shadow-xs ring-1 ring-inset ring-border-subtle transition-colors @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                    } else {
                        "flex h-9 cursor-pointer items-center gap-2 rounded-md px-2 text-muted-foreground transition-colors hover:bg-card/65 hover:text-foreground @max-[12rem]:gap-1.5 @max-[12rem]:px-1"
                    },
                    onmouseenter: move |_| hovered.set(true),
                    onmouseleave: move |_| hovered.set(false),
                    onclick: move |event| {
                        if drag_state().is_some_and(|drag| drag.active) {
                            event.prevent_default();
                            event.stop_propagation();
                            return;
                        }
                        let observed = {
                            let state = layout.binding.state.read();
                            let Some(sheet) = &state.side_sheet else {
                                return;
                            };
                            let Some(pane) = sheet.panes.iter().find(|pane| pane.id == pane_id) else {
                                return;
                            };
                            if !pane.stacks.iter().any(|stack| stack.id == stack_id) {
                                return;
                            }
                            pane.stacks
                                .iter()
                                .find(|stack| stack.is_active)
                                .map(|stack| stack.id)
                        };
                        let _ = OptimisticMap::from((
                            layout.selected_stacks,
                            pane_id,
                            observed,
                            Some(stack_id),
                        ));
                        if send(&crate::event::SideSheetStackActivateRequest { pane_id, stack_id }).is_err() {
                            let _ = OptimisticMap::from((layout.selected_stacks, &pane_id));
                        }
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
                    on_select: move |_: String| {
                        let _ = send(&BookmarkAddRequest {
                            metadata: bookmark_metadata.clone(),
                            folder: None,
                        });
                    },
                    {translate("layout-bookmark")}
                }
                for (index, folder) in folders.iter().enumerate() {
                    ContextMenuItem {
                        key: "{folder.uuid}",
                        index: 1usize + index,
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
                    {translate_with(
                        "layout-bookmark-in",
                        &[("folder", TranslationValue::String(&folder.label))],
                    )}
                    }
                }
                ContextMenuItem {
                    index: pin_index,
                    on_select: move |_: String| {
                        let _ = send(&BookmarkPinUrlRequest {
                            metadata: pin_metadata.clone(),
                        });
                    },
                    {translate("layout-pin")}
                }
                ExternalBrowserMenuItem { url: stack.url.clone(), index: pin_index + 1 }
            }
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
        return rsx! { LoadingIcon {} };
    }
    if let Ok(SessionRoute::Session(id)) = SessionRoute::try_from(url.as_str()) {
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
            app_scheme: Some("vmux".to_string()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct StackTitle(pub(super) &'static str);

impl From<&str> for StackTitle {
    fn from(title: &str) -> Self {
        if !title.contains(' ') && title.contains('/') {
            Self("truncate-fade-start")
        } else {
            Self("truncate-fade")
        }
    }
}

struct StackDisplayTitle(String);

impl From<&StackNode> for StackDisplayTitle {
    fn from(stack: &StackNode) -> Self {
        let title = if let Ok(route) = vmux_api::VmuxRoute::try_from(stack.url.as_str()) {
            if route.as_ref().host_str() == Some("start") && route.as_ref().path() == "/" {
                translate("start-title")
            } else if route.as_ref().host_str() == Some("settings") && route.as_ref().path() == "/"
            {
                translate("settings-title")
            } else if stack.url.is_empty() && stack.title == "New Stack" {
                translate("layout-new-stack")
            } else {
                stack.title.clone()
            }
        } else if stack.url.is_empty() && stack.title == "New Stack" {
            translate("layout-new-stack")
        } else {
            stack.title.clone()
        };
        if !title.trim().is_empty() {
            if !title.contains(' ')
                && title.contains('/')
                && let Some(leaf) = title.rsplit('/').next()
                && leaf.chars().count() >= 18
            {
                return Self(leaf.to_string());
            }
            return Self(title);
        }
        if let Ok(host) = <&str>::try_from(FaviconUrl(&stack.url)) {
            return Self(host.to_string());
        }
        if stack.is_loading {
            return Self(translate("layout-loading"));
        }
        if stack.url.is_empty() {
            return Self(translate("layout-new-stack"));
        }
        Self(stack.url.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{StackDisplayTitle, StackNode, StackTitle};

    #[test]
    fn truncate_class_uses_start_fade_only_for_path_like_titles() {
        assert_eq!(
            StackTitle::from("crates/product/vmux_layout/src/ui/stack.rs").0,
            "truncate-fade-start"
        );
        assert_eq!(
            StackTitle::from("Inspect website/src/features.rs and summarize how the layout works")
                .0,
            "truncate-fade"
        );
        assert_eq!(
            StackTitle::from("Layout showcase summary").0,
            "truncate-fade"
        );
    }

    #[test]
    fn display_title_keeps_long_leaf_name_without_parent_prefix() {
        let node = StackNode {
            id: 1,
            agent_id: None,
            title: "projects/worktree-retry-policy".into(),
            url: "vmux://terminal/1".into(),
            icon: Default::default(),
            is_active: true,
            is_loading: false,
            is_dirty: false,
            bg_color: None,
        };
        let resolved = StackDisplayTitle::from(&node).0;
        assert_eq!(resolved, "worktree-retry-policy");
        assert_eq!(StackTitle::from(resolved.as_str()).0, "truncate-fade");
    }
}
