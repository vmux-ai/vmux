use std::collections::HashMap;

use bevy::prelude::*;
use bevy_cef::core::prelude::WebviewCommittedNavigationEvent;
use bevy_cef::prelude::{Browsers, CefConsoleReceiver, SnapshotResult};

use super::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleRecorded, PageDispatchedSnapshots,
    PageDocRevision, PageScriptDispatch, PageSnapshotCompleted, PageSnapshotDispatch,
};

#[derive(Resource, Default)]
struct CefPendingSnapshots {
    pending: HashMap<String, (Entity, PageDocRevision)>,
}

pub(super) struct CefPageBackendPlugin;

impl Plugin for CefPageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CefPendingSnapshots>().add_systems(
            Update,
            (
                sync_revisions.before(PageAutomationSet::Prepare),
                (dispatch_scripts, dispatch_snapshots)
                    .chain()
                    .in_set(PageAutomationSet::Dispatch),
                (drain_snapshots, drain_console).in_set(PageAutomationSet::Drain),
            ),
        );
    }
}

fn sync_revisions(
    mut committed: MessageReader<WebviewCommittedNavigationEvent>,
    mut revisions: Query<&mut PageDocRevision>,
    mut consoles: Query<&mut PageConsoleBuffer>,
    mut commands: Commands,
) {
    for event in committed.read() {
        if !event.is_main_frame {
            continue;
        }
        if let Ok(mut revision) = revisions.get_mut(event.webview) {
            revision.navigation_revision = revision.navigation_revision.wrapping_add(1).max(1);
        } else {
            commands.entity(event.webview).try_insert(PageDocRevision {
                surface_generation: 0,
                navigation_revision: 1,
            });
        }
        commands
            .entity(event.webview)
            .try_remove::<crate::snapshot::LastSnapshotRefs>();
        if let Ok(mut buffer) = consoles.get_mut(event.webview) {
            buffer.entries.clear();
        }
    }
}

fn dispatch_scripts(
    mut scripts: MessageReader<PageScriptDispatch>,
    cef_browsers: Option<NonSend<Browsers>>,
) {
    let Some(cef_browsers) = cef_browsers else {
        return;
    };
    for dispatch in scripts.read() {
        if cef_browsers.has_browser(dispatch.webview) {
            cef_browsers.execute_js(&dispatch.webview, &dispatch.script);
        }
    }
}

fn dispatch_snapshots(
    mut requests: MessageReader<PageSnapshotDispatch>,
    cef_browsers: Option<NonSend<Browsers>>,
    mut dispatched: ResMut<PageDispatchedSnapshots>,
    mut pending: ResMut<CefPendingSnapshots>,
) {
    let Some(cef_browsers) = cef_browsers else {
        return;
    };
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        if cef_browsers.request_snapshot(&request.webview, &request.request_id) {
            dispatched.claimed.insert(request.request_id.clone());
            pending.pending.insert(
                request.request_id.clone(),
                (request.webview, request.doc_revision),
            );
        }
    }
}

fn drain_snapshots(
    mut results: MessageReader<SnapshotResult>,
    mut pending: ResMut<CefPendingSnapshots>,
    mut completed: MessageWriter<PageSnapshotCompleted>,
) {
    for result in results.read() {
        let doc_revision = pending
            .pending
            .remove(&result.request_id)
            .filter(|(webview, _)| *webview == result.webview)
            .map(|(_, revision)| revision)
            .unwrap_or_default();
        completed.write(PageSnapshotCompleted {
            request_id: result.request_id.clone(),
            webview: result.webview,
            doc_revision,
            result: Ok(result.json.clone()),
        });
    }
}

fn drain_console(
    receiver: Option<Res<CefConsoleReceiver>>,
    mut recorded: MessageWriter<PageConsoleRecorded>,
) {
    let Some(receiver) = receiver else {
        return;
    };
    while let Ok(event) = receiver.0.try_recv() {
        recorded.write(PageConsoleRecorded {
            webview: event.webview,
            level: event.level,
            text: event.text,
        });
    }
}
