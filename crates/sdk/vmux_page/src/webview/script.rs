use std::cell::Cell;
use std::rc::Rc;

use tracing::error;
#[cfg(target_os = "macos")]
use wry::WebViewBuilderExtMacos;

use crate::page::Page;

use super::route::PageRoutes;
use super::shim::Shim;
use super::{Appearance, WebView};

impl WebView {
    pub(super) fn configure_builder<'a>(
        page: &'static Page,
        appearance: Appearance,
        frame_capability_script: &str,
        navigation_page: Rc<Cell<&'static Page>>,
        routes: Rc<PageRoutes>,
    ) -> wry::WebViewBuilder<'a> {
        let builder = wry::WebViewBuilder::new();
        #[cfg(target_os = "macos")]
        let builder = match super::macos::SharedWebProcess::configuration() {
            Some(config) => builder.with_webview_configuration(config),
            None => builder,
        };
        let mut builder = builder
            .with_transparent(page.transparent)
            .with_background_color(appearance.surface_rgba(page.transparent))
            .with_visible(false)
            .with_initialization_script(frame_capability_script)
            .with_initialization_script(Shim::source())
            .with_navigation_handler(move |url| {
                PageRoutes::serves_document(&url, navigation_page.get())
            });
        for scheme in PageRoutes::custom_schemes(page) {
            let routes = routes.clone();
            builder =
                builder.with_asynchronous_custom_protocol(scheme.into(), move |_, req, res| {
                    routes.serve(req, res);
                });
        }
        builder
    }

    pub fn evaluate_script(&self, script: &str) -> bool {
        self.webview
            .evaluate_script(script)
            .map_err(|error| error!("vmux_page: script evaluation failed: {error}"))
            .is_ok()
    }

    pub fn evaluate_script_with_callback(
        &self,
        script: &str,
        callback: impl Fn(String) + Send + 'static,
    ) -> bool {
        if !self.navigation_committed.get() {
            return false;
        }
        self.webview
            .evaluate_script_with_callback(script, callback)
            .map_err(|error| error!("vmux_page: script evaluation failed: {error}"))
            .is_ok()
    }

    pub fn set_interactive(&self, interactive: bool) -> u64 {
        let blocked = !interactive;
        if self.blocked.replace(blocked) != blocked {
            if blocked {
                self.dom.cancel_pending_reads();
            }
            let previous_epoch = self.ipc_epoch.get();
            let epoch = previous_epoch.wrapping_add(1).max(1);
            self.ipc_epoch.set(epoch);
            self.dom.interaction_epoch_changed(previous_epoch);
        }
        self.interactive_sync_pending.set(true);
        self.interactive_sync_attempted.set(false);
        self.sync_interactive_state();
        self.ipc_epoch.get()
    }

    pub fn sync_interactive_state(&self) {
        if !self.interactive_sync_pending.get() || self.interactive_sync_attempted.replace(true) {
            return;
        }
        let inert = if self.blocked.get() { "true" } else { "false" };
        let script = format!(
            "(()=>{{globalThis.__vmuxIpcEpoch={};const apply=()=>{{if({inert}&&document.activeElement instanceof HTMLElement)document.activeElement.blur();if(document.body)document.body.inert={inert};}};if(document.body)apply();else document.addEventListener('DOMContentLoaded',apply,{{once:true}});}})();",
            self.ipc_epoch.get()
        );
        if self.evaluate_script(&script) {
            self.interactive_sync_pending.set(false);
        } else {
            self.interactive_sync_attempted.set(false);
            self.waker.wake();
        }
    }
}
