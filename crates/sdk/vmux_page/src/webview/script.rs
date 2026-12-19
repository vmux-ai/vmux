use tracing::error;

use super::WebView;

impl WebView {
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
