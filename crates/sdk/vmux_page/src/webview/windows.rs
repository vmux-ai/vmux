use tracing::error;
use wry::{Theme, WebViewExtWindows};

use super::Appearance;

pub struct WindowsWebView<'a>(pub &'a wry::WebView);

impl WindowsWebView<'_> {
    pub fn reload_ignore_cache(&self) -> bool {
        self.0
            .reload()
            .inspect_err(|e| error!("vmux_page: reload failed on Windows: {e}"))
            .is_ok()
    }

    pub fn bounds(&self) -> Option<wry::Rect> {
        self.0.bounds().ok()
    }

    pub fn set_appearance(&self, appearance: Appearance, transparent: bool) {
        let theme = match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
            Appearance::System => Theme::Auto,
        };
        if let Err(error) = self.0.set_theme(theme) {
            error!("vmux_page: set_theme failed on Windows: {error}");
        }
        let rgba = appearance.surface_rgba(transparent);
        if let Err(error) = self.0.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Windows: {error}");
        }
    }
}
