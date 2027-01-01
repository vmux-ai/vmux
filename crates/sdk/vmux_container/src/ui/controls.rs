use dioxus::prelude::*;

use crate::{ChangeOperation, Snapshot};

use super::callbacks::Callbacks;

impl From<&Snapshot> for &'static str {
    fn from(state: &Snapshot) -> Self {
        if state.stopping || state.phase == "stopping" {
            return "stopping";
        }
        if state.starting || state.phase == "created" {
            return "starting";
        }
        if state.phase == "failed" {
            return "dead";
        }
        if state.running && !state.ready && state.phase != "ready" {
            return "starting";
        }
        if state.running {
            return "running";
        }
        "exited"
    }
}

impl From<&Snapshot> for bool {
    fn from(state: &Snapshot) -> Self {
        (state.ready || (state.running && state.phase == "ready"))
            && !state.stopping
            && state.phase != "stopping"
    }
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub(super) state: ReadSignal<Snapshot>,
    pub(super) pending: Signal<Option<Pending>>,
    pub(super) error: Signal<String>,
    pub(super) callbacks: Callbacks,
}

impl From<Controls> for Snapshot {
    fn from(controls: Controls) -> Self {
        let mut snapshot = (controls.state)();
        if let Some(pending) = (controls.pending)() {
            snapshot = Self::from((snapshot, &pending));
        }
        if !(controls.error)().is_empty() {
            snapshot.error = (controls.error)();
        }
        snapshot
    }
}

impl From<(Controls, Intent)> for Controls {
    fn from((mut controls, intent): (Controls, Intent)) -> Self {
        if let Intent::Containers { ids, .. } = &intent
            && ids.is_empty()
        {
            return controls;
        }
        let starting = controls.state.read().starting
            || controls.pending.read().as_ref().is_some_and(|pending| {
                matches!(
                    pending.intent,
                    Intent::Start
                        | Intent::Containers {
                            operation: ChangeOperation::Start,
                            ..
                        }
                )
            });
        let replace = matches!(intent, Intent::Stop) && starting;
        if !replace && (controls.pending.peek().is_some() || controls.state.peek().busy) {
            return controls;
        }
        controls.error.set(String::new());
        match &intent {
            Intent::Start => controls.callbacks.on_start_engine.call(()),
            Intent::Stop => controls.callbacks.on_stop_engine.call(()),
            Intent::Containers { ids, operation } => controls
                .callbacks
                .on_container_operation
                .call((ids.clone(), *operation)),
        }
        let revision = controls.state.peek().control_revision;
        controls.pending.set(Some(Pending { revision, intent }));
        controls
    }
}

#[derive(Clone)]
pub(super) struct Pending {
    pub(super) revision: u64,
    pub(super) intent: Intent,
}

impl From<(Snapshot, &Pending)> for Snapshot {
    fn from((mut snapshot, pending): (Snapshot, &Pending)) -> Self {
        let finished = if snapshot.control_revision == pending.revision {
            false
        } else if !snapshot.control_error.is_empty() || !snapshot.inventory_error.is_empty() {
            true
        } else {
            match &pending.intent {
                Intent::Start => snapshot.ready,
                Intent::Stop => !snapshot.running,
                Intent::Containers { .. } => {
                    !bool::from(&snapshot)
                        || (snapshot.inventory_ready
                            && snapshot.inventory_error.is_empty()
                            && snapshot.inventory_revision == snapshot.engine_revision)
                }
            }
        };
        if finished {
            return snapshot;
        }
        snapshot.busy = true;
        if snapshot.error == snapshot.control_error {
            snapshot.error.clear();
        }
        match &pending.intent {
            Intent::Start => snapshot.starting = true,
            Intent::Stop => {
                snapshot.starting = false;
                snapshot.stopping = true;
            }
            Intent::Containers { ids, operation } => {
                if *operation == ChangeOperation::Start && !bool::from(&snapshot) {
                    snapshot.starting = true;
                }
                if *operation == ChangeOperation::Remove {
                    snapshot.containers.retain(|entry| !ids.contains(&entry.id));
                    return snapshot;
                }
                for entry in &mut snapshot.containers {
                    if !ids.contains(&entry.id) {
                        continue;
                    }
                    if *operation == ChangeOperation::Start
                        && matches!(entry.state.as_str(), "running" | "restarting" | "paused")
                    {
                        continue;
                    }
                    entry.state = match operation {
                        ChangeOperation::Start => "starting",
                        ChangeOperation::Stop => "stopping",
                        ChangeOperation::Restart => "restarting",
                        ChangeOperation::Remove => unreachable!(),
                    }
                    .into();
                    entry.status.clear();
                }
            }
        }
        snapshot
    }
}

#[derive(Clone)]
pub(super) enum Intent {
    Start,
    Stop,
    Containers {
        ids: Vec<String>,
        operation: ChangeOperation,
    },
}
