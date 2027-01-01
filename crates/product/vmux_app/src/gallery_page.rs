use bevy_app::{App, Plugin};
use dioxus::prelude::*;
use vmux_api::address::PageAddressUiState;
use vmux_ecs::page::{HostedUiPlugin, PageHydrationPlugin};
use vmux_gallery::ui::{Callbacks, Page};
use vmux_gallery::{ArgsPatch, GalleryPlugin, Preview, Snapshot};
use vmux_ui::components::page_address::PageBreadcrumbs;
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::navigation::PageNavigation;
use vmux_ui::theme::ThemeUiState;

use bridge::GalleryEventBridgePlugin;
use contract::{
    GalleryAgentRequest, GalleryAttachRequest, GalleryBranchRequest, GalleryCheckedRequest,
    GalleryChoiceRequest, GalleryClickRequest, GalleryConfigureRequest, GalleryCursorRequest,
    GalleryDialogRequest, GalleryDisabledRequest, GalleryEffortRequest, GalleryIconFilterRequest,
    GalleryIconSizeRequest, GalleryMenuRequest, GalleryModelRequest, GalleryPasteRequest,
    GalleryPermissionRequest, GalleryPresetRequest, GalleryProgressRequest, GalleryProjectRequest,
    GalleryRemoveAttachmentRequest, GalleryResetRequest, GallerySidebarFilterRequest,
    GalleryStatusRequest, GalleryStopRequest, GallerySubmitRequest, GalleryTextRequest,
    GalleryUiState,
};

mod bridge;
mod contract;

#[vmux_page::page(
    owner = crate::plugin::Feature,
    page = "gallery",
    component = GalleryPageView,
    states = [
        PageAddressUiState,
        ThemeUiState,
        GalleryUiState
    ],
    subtree
)]
pub(crate) struct GalleryPage;

pub(crate) struct GalleryPagePlugin;

impl Plugin for GalleryPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            GalleryPage::plugin(),
            HostedUiPlugin::<Preview>::new(GalleryPage::manifest()),
            PageHydrationPlugin::<GalleryPlugin>::from((
                GalleryPage::manifest().url,
                GalleryPage::manifest().owns_subtree,
            )),
            GalleryEventBridgePlugin,
        ));
    }
}

#[component]
fn GalleryPageView() -> Element {
    let binding = use_ui_state::<GalleryUiState>();
    let current = (binding.state)();
    let page_address = (use_ui_state::<PageAddressUiState>().state)();
    let address = page_address
        .address
        .unwrap_or_else(|| current.address.clone());
    let error = (binding.error)();
    let snapshot = Snapshot::from(&current);
    let callbacks = Callbacks {
        on_navigate: EventHandler::new(move |(slug, event): (String, MouseEvent)| {
            let () = PageNavigation::from((format!("vmux://ui/{slug}"), &event)).into();
        }),
        on_disabled: EventHandler::new(move |disabled: bool| {
            let _ = send(&GalleryDisabledRequest { disabled });
        }),
        on_text: EventHandler::new(move |(revision, text): (u64, String)| {
            let _ = send(&GalleryTextRequest { revision, text });
        }),
        on_checked: EventHandler::new(move |(revision, checked): (u64, bool)| {
            let _ = send(&GalleryCheckedRequest { revision, checked });
        }),
        on_choice: EventHandler::new(move |(revision, choice): (u64, String)| {
            let _ = send(&GalleryChoiceRequest { revision, choice });
        }),
        on_dialog: EventHandler::new(move |(revision, open): (u64, bool)| {
            let _ = send(&GalleryDialogRequest { revision, open });
        }),
        on_progress: EventHandler::new(move |(revision, value): (u64, f64)| {
            let _ = send(&GalleryProgressRequest { revision, value });
        }),
        on_click: EventHandler::new(move |(revision, label): (u64, String)| {
            let _ = send(&GalleryClickRequest { revision, label });
        }),
        on_reset: EventHandler::new(move |()| {
            let _ = send(&GalleryResetRequest);
        }),
        on_menu: EventHandler::new(move |(revision, menu): (u64, String)| {
            let _ = send(&GalleryMenuRequest { revision, menu });
        }),
        on_cursor: EventHandler::new(move |(revision, cursor): (u64, usize)| {
            let _ = send(&GalleryCursorRequest { revision, cursor });
        }),
        on_agent: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryAgentRequest { revision, value });
        }),
        on_model: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryModelRequest { revision, value });
        }),
        on_effort: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryEffortRequest { revision, value });
        }),
        on_permission: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryPermissionRequest { revision, value });
        }),
        on_project: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryProjectRequest { revision, value });
        }),
        on_branch: EventHandler::new(move |(revision, value): (u64, String)| {
            let _ = send(&GalleryBranchRequest { revision, value });
        }),
        on_submit: EventHandler::new(move |revision: u64| {
            let _ = send(&GallerySubmitRequest { revision });
        }),
        on_stop: EventHandler::new(move |revision: u64| {
            let _ = send(&GalleryStopRequest { revision });
        }),
        on_attach: EventHandler::new(move |revision: u64| {
            let _ = send(&GalleryAttachRequest { revision });
        }),
        on_remove_attachment: EventHandler::new(move |(revision, index): (u64, usize)| {
            let _ = send(&GalleryRemoveAttachmentRequest { revision, index });
        }),
        on_paste: EventHandler::new(move |revision: u64| {
            let _ = send(&GalleryPasteRequest { revision });
        }),
        on_status: EventHandler::new(move |(revision, status): (u64, String)| {
            let _ = send(&GalleryStatusRequest { revision, status });
        }),
        on_configure: EventHandler::new(move |(revision, args): (u64, ArgsPatch)| {
            let _ = send(&GalleryConfigureRequest { revision, args });
        }),
        on_preset: EventHandler::new(move |(revision, index): (u64, usize)| {
            let _ = send(&GalleryPresetRequest { revision, index });
        }),
        on_sidebar_filter: EventHandler::new(move |filter: String| {
            let _ = send(&GallerySidebarFilterRequest { filter });
        }),
        on_icon_filter: EventHandler::new(move |filter: String| {
            let _ = send(&GalleryIconFilterRequest { filter });
        }),
        on_icon_size: EventHandler::new(move |size: u16| {
            let _ = send(&GalleryIconSizeRequest { size });
        }),
    };

    rsx! {
        Page {
            state: snapshot,
            header_prefix: Some(rsx! { PageBreadcrumbs { state: current.address.clone() } }),
            address,
            favicon_base_url: "vmux://ui/assets/favicons".to_string(),
            error,
            callbacks,
        }
    }
}
