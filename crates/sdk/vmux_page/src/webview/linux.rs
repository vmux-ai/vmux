use tracing::error;

use super::{Appearance, WebView};

pub(super) struct Gtk;

impl Gtk {
    pub(super) fn ensure_initialized(&self) -> Result<(), wry::Error> {
        if gtk::is_initialized() {
            return Ok(());
        }
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().map_err(|_| wry::Error::UnsupportedWindowHandle)
    }

    pub(super) fn pump_events(&self) {
        if !gtk::is_initialized() {
            return;
        }
        while gtk::events_pending() {
            gtk::main_iteration_do(false);
        }
    }
}

impl WebView {
    pub fn reload_ignore_cache(&self) -> bool {
        self.reload()
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        self.appearance.set(appearance);
        let rgba = appearance.surface_rgba(self.page.get().transparent);
        if let Err(error) = self.webview.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Linux: {error}");
        }
    }
}
