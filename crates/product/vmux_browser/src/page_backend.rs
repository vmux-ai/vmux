use bevy::prelude::*;
pub(crate) use vmux_webview::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded,
    PageDispatchedEvals, PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted,
    PageEvalDispatch, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch, WebviewAutomationPlugin,
};

use crate::platform::{BrowserPlatform, Host};

mod cef;
#[cfg(test)]
mod tests;
#[cfg(target_os = "macos")]
pub(crate) mod wkwebview;

pub(crate) struct PageBackendPlugin;

impl Plugin for PageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WebviewAutomationPlugin)
            .configure_sets(
                PostUpdate,
                (
                    PageAutomationSet::Prepare,
                    PageAutomationSet::Dispatch,
                    PageAutomationSet::RejectUnclaimed,
                    PageAutomationSet::Drain,
                    PageAutomationSet::Record,
                    PageAutomationSet::Complete,
                )
                    .in_set(crate::BrowserSystemSet::Snapshot)
                    .after(crate::BrowserSystemSet::Scroll),
            )
            .add_plugins((
                cef::CefPageBackendPlugin,
                crate::page_read::PageReadPlugin,
                crate::page_wait::PageWaitPlugin,
                crate::page_console::PageConsolePlugin,
                crate::page_network::PageNetworkPlugin,
                crate::page_eval::PageEvalPlugin,
            ));
        Host::install_page_backend(app);
    }
}
