#![allow(non_snake_case)]

use std::cell::RefCell;
use std::rc::Rc;

use self::extension::{ExtensionPopupModal, use_toolbar_anchor};
use self::header::HeaderView;
use self::side_sheet::SideSheetView;
use self::state::LayoutUi;
use self::workflow::{WorkflowPopup, use_workflow_modal_handle};
use dioxus::prelude::*;
#[cfg(feature = "host")]
pub(crate) use error::ErrorPage;
use vmux_page::{
    LayoutOverlayActivation, LayoutOverlayFrame, LayoutOverlayRenderers, LayoutOverlaySlots,
};
use vmux_ui::command_bar::CommandBarPanel;
use vmux_ui::components::dropdown::Dropdown;
use vmux_ui::hooks::{send, use_theme, use_ui_selector, use_versioned_effect_from_current};

use crate::event::{LayoutOverlayEvent, LayoutOverlayKind};

mod active_session;
mod bookmark;
mod browser_modal;
mod error;
mod extension;
mod feedback;
mod header;
mod popup;
mod remote;
mod side_sheet;
mod stack;
mod state;
mod tab_drag;
mod update;
mod window_drag;
mod workflow;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_ui::theme::ThemeUiState, crate::state::LayoutUiState, vmux_api::extension::ExtensionsUiState, vmux_api::command_bar::CommandBarUiState, vmux_api::input::KeyClaimsUiState, vmux_api::annotation::AnnotationUiState],
    placement = layout,
    takes = LayoutOverlaySlots,
    reactive_takes,
    transparent,
    stylesheet = "./assets/index.css",
    body_class = "m-0 flex h-full min-h-0 flex-col overflow-hidden bg-transparent p-0 text-foreground antialiased"
)]
pub struct LayoutPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    use_toolbar_anchor();
    use_workflow_modal_handle();
    let layout_ui = LayoutUi::from(());
    use_context_provider(|| layout_ui);
    let layout = use_ui_selector(layout_ui.binding, |state| state.layout.unwrap_or_default());
    let active_page = use_ui_selector(layout_ui.binding, |state| {
        state
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_page.as_ref())
            .map(|page| (page.url.clone(), page.title.clone()))
            .unwrap_or_default()
    });
    let geometry: crate::event::LayoutGeometry = layout();
    let (active_url, active_title) = active_page();
    let main_cef_left = if geometry.side_sheet_open {
        geometry.window_pad_left + geometry.side_sheet_width + geometry.pane_gap
    } else {
        geometry.window_pad_left
    };
    let center_offset = (main_cef_left - geometry.window_pad_right) / 2.0;
    let content_top = if geometry.header_open {
        geometry.header_top.unwrap_or(geometry.window_pad_top) + geometry.header_height
    } else {
        geometry.window_pad_top
    };
    let page_kind = if active_url.starts_with("git://") || active_url.starts_with("vmux://git") {
        "git"
    } else if active_url.starts_with("file://") {
        "file"
    } else if active_url.starts_with("http://") || active_url.starts_with("https://") {
        "browser"
    } else {
        "page"
    };
    let next_overlay_frame = LayoutOverlayFrame {
        active_url,
        active_title,
        page_kind: page_kind.to_string(),
        left_px: main_cef_left,
        top_px: content_top,
        right_px: geometry.window_pad_right,
        bottom_px: geometry.window_pad_bottom,
    };
    let overlays = try_consume_context::<LayoutOverlaySlots>()
        .map(|slots| slots.0)
        .unwrap_or_default();
    let renderers = try_consume_context::<LayoutOverlayRenderers>();

    rsx! {
        div {
            class: "fixed inset-0 pointer-events-none text-foreground",
            style: "--vmux-command-bar-center-offset:{center_offset}px;",
            SideSheetView {}
            HeaderView {}
            CommandBarPanel {}
            for slot in overlays {
                if renderers
                    .as_ref()
                    .and_then(|map| map.0.borrow().get(slot).copied())
                    .is_some()
                {
                    LayoutOverlayHost {
                        key: "{slot}",
                        slot,
                        frame: next_overlay_frame.clone(),
                        on_overlay_active: move |active| {
                            let _ = send(&LayoutOverlayEvent {
                                id: "annotation-overlay".to_string(),
                                active,
                                kind: LayoutOverlayKind::Panel,
                            });
                        },
                    }
                }
            }
            ExtensionPopup {}
            AuthenticationPopup {}
            WorkflowPopup {}
            feedback::FeedbackShell {}
        }
    }
}

#[component]
fn LayoutOverlayHost(
    slot: &'static str,
    frame: LayoutOverlayFrame,
    on_overlay_active: EventHandler<bool>,
) -> Element {
    let Some(render) = try_consume_context::<LayoutOverlayRenderers>()
        .and_then(|map| map.0.borrow().get(slot).copied())
    else {
        return rsx! {};
    };
    provide_context(frame);
    provide_context(LayoutOverlayActivation(on_overlay_active));
    render()
}

#[component]
fn AuthenticationPopup() -> Element {
    let popup = use_ui_selector(use_context::<LayoutUi>().binding, |state| {
        state.browser_modal.clone()
    })();
    if popup.id.is_empty() {
        return rsx! {};
    }
    rsx! { browser_modal::BrowserModal { key: "{popup.id}", popup } }
}

#[component]
fn ExtensionPopup() -> Element {
    let popup = use_ui_selector(use_context::<LayoutUi>().binding, |state| {
        (
            state.extension_popup.clone(),
            state.extension_popup_size.clone(),
        )
    });
    let (popup, preferred_size) = popup();
    if popup.id.is_empty() {
        return rsx! {};
    }

    rsx! {
        ExtensionPopupModal {
            popup,
            preferred_size,
        }
    }
}

#[component]
pub(super) fn LayoutDropdown(
    id: String,
    open: bool,
    #[props(default)] class: String,
    #[props(default)] keyboard_navigation: bool,
    #[props(default)] dismiss_on_mouseleave: bool,
    on_dismiss: EventHandler<()>,
    children: Element,
) -> Element {
    let dismiss_revision = use_ui_selector(use_context::<LayoutUi>().binding, |state| {
        state.overlay_dismiss_revision
    });
    let mut is_open = use_signal(|| open);
    if *is_open.peek() != open {
        is_open.set(open);
    }
    use_versioned_effect_from_current(
        *dismiss_revision.peek(),
        move || Some((dismiss_revision(), ())),
        move |()| {
            if *is_open.peek() {
                on_dismiss.call(());
            }
        },
    );
    let active_overlay = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let effect_overlay = Rc::clone(&active_overlay);
    let overlay_id = id.clone();
    use_effect(use_reactive!(|(overlay_id, open)| {
        let target = open.then(|| overlay_id.clone());
        let mut current = effect_overlay.borrow_mut();
        if *current == target {
            return;
        }
        if let Some(prev) = current.take() {
            let _ = send(&LayoutOverlayEvent {
                id: prev,
                active: false,
                kind: LayoutOverlayKind::Popover,
            });
        }
        if let Some(next) = target {
            let _ = send(&LayoutOverlayEvent {
                id: next.clone(),
                active: true,
                kind: LayoutOverlayKind::Popover,
            });
            *current = Some(next);
        }
    }));
    use_drop(move || {
        if let Some(prev) = active_overlay.borrow_mut().take() {
            let _ = send(&LayoutOverlayEvent {
                id: prev,
                active: false,
                kind: LayoutOverlayKind::Popover,
            });
        }
    });
    rsx! {
        Dropdown {
            open,
            class,
            keyboard_navigation,
            dismiss_on_mouseleave,
            on_dismiss,
            {children}
        }
    }
}
