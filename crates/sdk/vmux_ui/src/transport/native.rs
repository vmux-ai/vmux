use dioxus::prelude::Signal;

use crate::transport::Host;
use crate::transport::PageHost;

impl Host {
    pub(crate) fn fallback() -> Option<&'static dyn PageHost> {
        None
    }

    pub(crate) fn schedule_listener_retry(_retry_tick: Signal<u32>, _current: u32) {}

    pub(crate) fn scroll_item_into_view(item_id: &str) -> bool {
        let _ = Host::with_installed(|host| host.scroll_element_into_view(item_id));
        true
    }

    pub(crate) fn scroll_item_into_view_vertical(item_id: &str) -> bool {
        let _ = Host::with_installed(|host| host.scroll_element_into_view_vertical(item_id));
        true
    }

    pub(crate) fn set_root_radius(radius: f32) {
        if !radius.is_finite() {
            return;
        }
        let clamped = radius.max(0.0);
        Host::run_script(format!(
            "document.documentElement.style.setProperty('--radius','{clamped}px');"
        ));
    }

    pub(crate) fn set_root_language(locale: &str, direction: &str) {
        let Ok(locale) = serde_json::to_string(locale) else {
            return;
        };
        let Ok(direction) = serde_json::to_string(direction) else {
            return;
        };
        Host::run_script(format!(
            "document.documentElement.lang={locale};document.documentElement.dir={direction};"
        ));
    }
}
