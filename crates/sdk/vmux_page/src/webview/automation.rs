use std::collections::{HashMap, HashSet, VecDeque};

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::*;
use serde::Serialize;

pub use ConsoleBuffer as PageConsoleBuffer;
pub use ConsoleEntry as PageConsoleEntry;
pub use ConsoleRecorded as PageConsoleRecorded;
pub use DispatchedEvals as PageDispatchedEvals;
pub use DispatchedSnapshots as PageDispatchedSnapshots;
pub use DocRevision as PageDocRevision;
pub use EvalCompleted as PageEvalCompleted;
pub use EvalDispatch as PageEvalDispatch;
pub use NetworkBuffer as PageNetworkBuffer;
pub use NetworkEntry as PageNetworkEntry;
pub use NetworkRecorded as PageNetworkRecorded;
pub use ScriptDispatch as PageScriptDispatch;
pub use SnapshotCompleted as PageSnapshotCompleted;
pub use SnapshotDispatch as PageSnapshotDispatch;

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
pub struct DocRevision {
    pub surface_generation: u64,
    pub navigation_revision: u64,
}

#[derive(Message, Clone, Debug)]
pub struct SnapshotDispatch {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: DocRevision,
}

#[derive(Message, Clone, Debug)]
pub struct SnapshotCompleted {
    pub request_id: String,
    pub webview: Entity,
    pub doc_revision: DocRevision,
    pub result: Result<String, String>,
}

#[derive(Message, Clone, Debug)]
pub struct ScriptDispatch {
    pub webview: Entity,
    pub script: String,
}

#[derive(Message, Clone, Debug)]
pub struct ConsoleRecorded {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConsoleEntry {
    pub level: String,
    pub text: String,
}

#[derive(Component, Default, Clone, Debug)]
pub struct ConsoleBuffer {
    pub entries: VecDeque<ConsoleEntry>,
}

#[derive(Message, Clone, Debug)]
pub struct NetworkRecorded {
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
pub struct NetworkEntry {
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub status: i32,
    pub status_text: String,
    pub bytes: i64,
    pub failed: bool,
}

#[derive(Component, Default, Clone, Debug)]
pub struct NetworkBuffer {
    pub entries: VecDeque<NetworkEntry>,
}

#[derive(Message, Clone, Debug)]
pub struct EvalDispatch {
    pub request_id: String,
    pub webview: Entity,
    pub expression: String,
}

#[derive(Message, Clone, Debug)]
pub struct EvalCompleted {
    pub request_id: String,
    pub webview: Entity,
    pub result: Result<String, String>,
}

#[derive(Component, Default)]
pub struct DispatchedSnapshots {
    pub claimed: HashSet<String>,
}

#[derive(Component, Default)]
pub struct DispatchedEvals {
    pub claimed: HashSet<String>,
}

pub struct WebviewAutomationPlugin;

impl Plugin for WebviewAutomationPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SnapshotDispatch>()
            .add_message::<SnapshotCompleted>()
            .add_message::<ScriptDispatch>()
            .add_message::<ConsoleRecorded>()
            .add_message::<NetworkRecorded>()
            .add_message::<EvalDispatch>()
            .add_message::<EvalCompleted>()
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
            .query::<&DispatchedSnapshots>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Page dispatched snapshots"),
                DispatchedSnapshots::default(),
            ));
        }
        if app
            .world_mut()
            .query::<&DispatchedEvals>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Page dispatched evals"),
                DispatchedEvals::default(),
            ));
        }
    }
}

fn clear_claimed(
    mut dispatched: Single<&mut DispatchedSnapshots>,
    mut evals: Single<&mut DispatchedEvals>,
) {
    dispatched.claimed.clear();
    evals.claimed.clear();
}

fn reject_unclaimed(
    mut requests: MessageReader<SnapshotDispatch>,
    dispatched: Single<&DispatchedSnapshots>,
    mut completed: MessageWriter<SnapshotCompleted>,
) {
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        completed.write(SnapshotCompleted {
            request_id: request.request_id.clone(),
            webview: request.webview,
            doc_revision: request.doc_revision,
            result: Err("no page backend available".to_string()),
        });
    }
}

fn reject_unclaimed_evals(
    mut requests: MessageReader<EvalDispatch>,
    dispatched: Single<&DispatchedEvals>,
    mut completed: MessageWriter<EvalCompleted>,
) {
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        completed.write(EvalCompleted {
            request_id: request.request_id.clone(),
            webview: request.webview,
            result: Err("no page backend available".to_string()),
        });
    }
}

fn record_console(
    mut reader: MessageReader<ConsoleRecorded>,
    mut buffers: Query<&mut ConsoleBuffer>,
    mut commands: Commands,
) {
    let mut created: HashMap<Entity, ConsoleBuffer> = HashMap::new();
    for event in reader.read() {
        let entry = ConsoleEntry {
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
    mut reader: MessageReader<NetworkRecorded>,
    mut buffers: Query<&mut NetworkBuffer>,
    mut commands: Commands,
) {
    let mut created: HashMap<Entity, NetworkBuffer> = HashMap::new();
    for event in reader.read() {
        let entry = NetworkEntry {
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
