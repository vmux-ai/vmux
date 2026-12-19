use std::collections::{HashSet, VecDeque};

use bevy::prelude::*;
use serde::Serialize;

mod cef;
#[cfg(test)]
mod tests;
#[cfg(target_os = "macos")]
mod wkwebview;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PageAutomationSet {
    Prepare,
    Dispatch,
    RejectUnclaimed,
    Drain,
    Complete,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PageDocRevision {
    pub surface_generation: u64,
    pub navigation_revision: u64,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct PageSnapshotDispatch {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: PageDocRevision,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct PageSnapshotCompleted {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: PageDocRevision,
    pub result: Result<String, String>,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct PageScriptDispatch {
    pub webview: Entity,
    pub script: String,
}

#[derive(Message, Clone, Debug)]
pub(crate) struct PageConsoleRecorded {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PageConsoleEntry {
    pub level: String,
    pub text: String,
}

#[derive(Component, Default, Clone, Debug)]
pub(crate) struct PageConsoleBuffer {
    pub entries: VecDeque<PageConsoleEntry>,
}

#[derive(Resource, Default)]
pub(crate) struct PageDispatchedSnapshots {
    pub claimed: HashSet<String>,
}

pub(crate) struct PageBackendPlugin;

impl Plugin for PageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PageDispatchedSnapshots>()
            .add_message::<PageSnapshotDispatch>()
            .add_message::<PageSnapshotCompleted>()
            .add_message::<PageScriptDispatch>()
            .add_message::<PageConsoleRecorded>()
            .configure_sets(
                Update,
                (
                    PageAutomationSet::Prepare,
                    PageAutomationSet::Dispatch,
                    PageAutomationSet::RejectUnclaimed,
                    PageAutomationSet::Drain,
                    PageAutomationSet::Complete,
                )
                    .chain()
                    .in_set(crate::BrowserSystemSet::Snapshot)
                    .after(crate::BrowserSystemSet::Scroll)
                    .after(vmux_command::WriteCommandRequests),
            )
            .add_systems(
                Update,
                clear_claimed
                    .before(PageAutomationSet::Dispatch)
                    .in_set(crate::BrowserSystemSet::Snapshot),
            )
            .add_systems(
                Update,
                reject_unclaimed.in_set(PageAutomationSet::RejectUnclaimed),
            )
            .add_plugins((
                cef::CefPageBackendPlugin,
                crate::page_read::PageReadPlugin,
                crate::page_wait::PageWaitPlugin,
                crate::page_console::PageConsolePlugin,
            ));
        #[cfg(target_os = "macos")]
        app.add_plugins(wkwebview::WkWebViewPageBackendPlugin);
    }
}

fn clear_claimed(mut dispatched: ResMut<PageDispatchedSnapshots>) {
    dispatched.claimed.clear();
}

fn reject_unclaimed(
    mut requests: MessageReader<PageSnapshotDispatch>,
    dispatched: Res<PageDispatchedSnapshots>,
    mut completed: MessageWriter<PageSnapshotCompleted>,
) {
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        completed.write(PageSnapshotCompleted {
            request_id: request.request_id.clone(),
            webview: request.webview,
            doc_revision: request.doc_revision,
            result: Err("no page backend available".to_string()),
        });
    }
}
