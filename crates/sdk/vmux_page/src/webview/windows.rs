use tracing::error;
use wry::{Theme, WebViewExtWindows};

use super::{Appearance, WebView};

impl WebView {
    pub fn reload_ignore_cache(&self) -> bool {
        self.reload()
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        self.appearance.set(appearance);
        let theme = match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
            Appearance::System => Theme::Auto,
        };
        if let Err(error) = self.webview.set_theme(theme) {
            error!("vmux_page: set_theme failed on Windows: {error}");
        }
        let rgba = appearance.surface_rgba(self.page.get().transparent);
        if let Err(error) = self.webview.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Windows: {error}");
        }
    }
}
