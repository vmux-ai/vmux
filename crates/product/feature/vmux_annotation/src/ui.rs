#[cfg(feature = "host")]
use dioxus::prelude::*;
#[cfg(feature = "host")]
use vmux_page::{LayoutOverlayActivation, LayoutOverlayFrame};

pub use overlay::AnnotationOverlay;
pub use tray::AnnotationTray;

mod overlay;
mod tray;

#[cfg(feature = "host")]
#[component]
pub fn AnnotationOverlaySlot() -> Element {
    let frame = consume_context::<LayoutOverlayFrame>();
    let activation = consume_context::<LayoutOverlayActivation>().0;
    rsx! {
        AnnotationOverlay {
            active_url: frame.active_url,
            active_title: frame.active_title,
            page_kind: frame.page_kind,
            left_px: frame.left_px,
            top_px: frame.top_px,
            right_px: frame.right_px,
            bottom_px: frame.bottom_px,
            on_overlay_active: activation,
        }
    }
}
