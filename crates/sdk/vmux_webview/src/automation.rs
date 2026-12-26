use std::collections::{HashMap, HashSet, VecDeque};

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use serde::Serialize;

const MAX_CONSOLE_ENTRIES: usize = 200;
const MAX_NETWORK_ENTRIES: usize = 200;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageAutomationSet {
    Prepare,
    Dispatch,
    RejectUnclaimed,
    Drain,
    Record,
    Complete,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageDocRevision {
    pub surface_generation: u64,
    pub navigation_revision: u64,
}

#[derive(Message, Clone, Debug)]
pub struct PageSnapshotDispatch {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: PageDocRevision,
}

#[derive(Message, Clone, Debug)]
pub struct PageSnapshotCompleted {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: PageDocRevision,
    pub result: Result<String, String>,
}

#[derive(Message, Clone, Debug)]
pub struct PageScriptDispatch {
    pub webview: Entity,
    pub script: String,
}

#[derive(Message, Clone, Debug)]
pub struct PageConsoleRecorded {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageConsoleEntry {
    pub level: String,
    pub text: String,
}

#[derive(Component, Default, Clone, Debug)]
pub struct PageConsoleBuffer {
    pub entries: VecDeque<PageConsoleEntry>,
}

#[derive(Message, Clone, Debug)]
pub struct PageNetworkRecorded {
    pub webview: Entity,
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub status: i32,
    pub status_text: String,
    pub bytes: i64,
    pub failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PageNetworkEntry {
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub status: i32,
    pub status_text: String,
    pub bytes: i64,
    pub failed: bool,
}

#[derive(Component, Default, Clone, Debug)]
pub struct PageNetworkBuffer {
    pub entries: VecDeque<PageNetworkEntry>,
}

#[derive(Message, Clone, Debug)]
pub struct PageEvalDispatch {
    pub request_id: String,
    pub webview: Entity,
    pub expression: String,
}

#[derive(Message, Clone, Debug)]
pub struct PageEvalCompleted {
    pub request_id: String,
    pub webview: Entity,
    pub result: Result<String, String>,
}

#[derive(Component, Default)]
pub struct PageDispatchedSnapshots {
    pub claimed: HashSet<String>,
}

#[derive(Component, Default)]
pub struct PageDispatchedEvals {
    pub claimed: HashSet<String>,
}

pub struct WebviewAutomationPlugin;

impl Plugin for WebviewAutomationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PageSnapshotDispatch>()
            .add_message::<PageSnapshotCompleted>()
            .add_message::<PageScriptDispatch>()
            .add_message::<PageConsoleRecorded>()
            .add_message::<PageNetworkRecorded>()
            .add_message::<PageEvalDispatch>()
            .add_message::<PageEvalCompleted>()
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
                    .chain(),
            )
            .add_systems(PostUpdate, clear_claimed.in_set(PageAutomationSet::Prepare))
            .add_systems(
                PostUpdate,
                (reject_unclaimed, reject_unclaimed_evals)
                    .in_set(PageAutomationSet::RejectUnclaimed),
            )
            .add_systems(
                PostUpdate,
                (record_console, record_network).in_set(PageAutomationSet::Record),
            );
        if app
            .world_mut()
            .query::<&PageDispatchedSnapshots>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Page dispatched snapshots"),
                PageDispatchedSnapshots::default(),
            ));
        }
        if app
            .world_mut()
            .query::<&PageDispatchedEvals>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Page dispatched evals"),
                PageDispatchedEvals::default(),
            ));
        }
    }
}

fn clear_claimed(
    mut dispatched: Single<&mut PageDispatchedSnapshots>,
    mut evals: Single<&mut PageDispatchedEvals>,
) {
    dispatched.claimed.clear();
    evals.claimed.clear();
}

fn reject_unclaimed(
    mut requests: MessageReader<PageSnapshotDispatch>,
    dispatched: Single<&PageDispatchedSnapshots>,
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

fn reject_unclaimed_evals(
    mut requests: MessageReader<PageEvalDispatch>,
    dispatched: Single<&PageDispatchedEvals>,
    mut completed: MessageWriter<PageEvalCompleted>,
) {
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        completed.write(PageEvalCompleted {
            request_id: request.request_id.clone(),
            webview: request.webview,
            result: Err("no page backend available".to_string()),
        });
    }
}

fn record_console(
    mut reader: MessageReader<PageConsoleRecorded>,
    mut buffers: Query<&mut PageConsoleBuffer>,
    mut commands: Commands,
) {
    let mut created: HashMap<Entity, PageConsoleBuffer> = HashMap::new();
    for event in reader.read() {
        let entry = PageConsoleEntry {
            level: event.level.clone(),
            text: event.text.clone(),
        };
        if let Ok(mut buffer) = buffers.get_mut(event.webview) {
            if buffer.entries.len() >= MAX_CONSOLE_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        } else {
            let buffer = created.entry(event.webview).or_default();
            if buffer.entries.len() >= MAX_CONSOLE_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        }
    }
    for (webview, buffer) in created {
        commands.entity(webview).try_insert(buffer);
    }
}

fn record_network(
    mut reader: MessageReader<PageNetworkRecorded>,
    mut buffers: Query<&mut PageNetworkBuffer>,
    mut commands: Commands,
) {
    let mut created: HashMap<Entity, PageNetworkBuffer> = HashMap::new();
    for event in reader.read() {
        let entry = PageNetworkEntry {
            url: event.url.clone(),
            method: event.method.clone(),
            resource_type: event.resource_type.clone(),
            status: event.status,
            status_text: event.status_text.clone(),
            bytes: event.bytes,
            failed: event.failed,
        };
        if let Ok(mut buffer) = buffers.get_mut(event.webview) {
            if buffer.entries.len() >= MAX_NETWORK_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        } else {
            let buffer = created.entry(event.webview).or_default();
            if buffer.entries.len() >= MAX_NETWORK_ENTRIES {
                buffer.entries.pop_front();
            }
            buffer.entries.push_back(entry);
        }
    }
    for (webview, buffer) in created {
        commands.entity(webview).try_insert(buffer);
    }
}
