#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

use tracing::error;

use super::PagePlatform;
use crate::webview::Appearance;

pub(crate) struct Host;

impl PagePlatform for Host {
    #[cfg(any(feature = "hot-reload", native_host))]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        super::unix::UnixRegularReadFlags::NOFOLLOW_NONBLOCK.apply(options);
    }

    fn ensure_webview_runtime() -> Result<(), wry::Error> {
        if gtk::is_initialized() {
            return Ok(());
        }
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().map_err(|_| wry::Error::UnsupportedWindowHandle)
    }

    fn pump_webview_events() {
        if !gtk::is_initialized() {
            return;
        }
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
}

pub struct LinuxWebView<'a>(pub &'a wry::WebView);

impl LinuxWebView<'_> {
    pub fn reload_ignore_cache(&self) -> bool {
        self.0
            .reload()
            .inspect_err(|e| error!("vmux_page: reload failed on Linux: {e}"))
            .is_ok()
    }

    pub fn bounds(&self) -> Option<wry::Rect> {
        self.0.bounds().ok()
    }

    pub fn set_appearance(&self, appearance: Appearance, transparent: bool) {
        let rgba = appearance.surface_rgba(transparent);
        if let Err(error) = self.0.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Linux: {error}");
        }
    }
}
