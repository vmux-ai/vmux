use dioxus::prelude::*;
use vmux_ui::hooks::{EventListenerError, send};

use crate::event::{
    ContainerChangeOperation, ContainerChangeRemoveRequest, ContainerChangeRestartRequest,
    ContainerChangeStartRequest, ContainerChangeStopRequest, ContainerStartRequest,
    ContainerStopRequest, ContainerUiState,
};

impl From<&ContainerUiState> for &'static str {
    fn from(state: &ContainerUiState) -> Self {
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

impl From<&ContainerUiState> for bool {
    fn from(state: &ContainerUiState) -> Self {
        (state.ready || (state.running && state.phase == "ready"))
            && !state.stopping
            && state.phase != "stopping"
    }
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub(super) state: Signal<ContainerUiState>,
    pub(super) pending: Signal<Option<Pending>>,
    pub(super) error: Signal<String>,
}

impl From<Controls> for ContainerUiState {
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
                            operation: ContainerChangeOperation::Start,
                            ..
                        }
                )
            });
        let replace = matches!(intent, Intent::Stop) && starting;
        if !replace && (controls.pending.peek().is_some() || controls.state.peek().busy) {
            return controls;
        }
        controls.error.set(String::new());
        match Pending::try_from((controls.state.peek().control_revision, intent)) {
            Ok(pending) => controls.pending.set(Some(pending)),
            Err(error) => {
                controls.pending.set(None);
                controls.error.set(error.to_string());
            }
        }
        controls
    }
}

#[derive(Clone)]
pub(super) struct Pending {
    pub(super) revision: u64,
    pub(super) intent: Intent,
}

impl TryFrom<(u64, Intent)> for Pending {
    type Error = EventListenerError;

    fn try_from((revision, intent): (u64, Intent)) -> Result<Self, Self::Error> {
        match &intent {
            Intent::Start => send(&ContainerStartRequest)?,
            Intent::Stop => send(&ContainerStopRequest)?,
            Intent::Containers { ids, operation } => match operation {
                ContainerChangeOperation::Start => {
                    send(&ContainerChangeStartRequest { ids: ids.clone() })?
                }
                ContainerChangeOperation::Stop => {
                    send(&ContainerChangeStopRequest { ids: ids.clone() })?
                }
                ContainerChangeOperation::Restart => {
                    send(&ContainerChangeRestartRequest { ids: ids.clone() })?
                }
                ContainerChangeOperation::Remove => {
                    send(&ContainerChangeRemoveRequest { ids: ids.clone() })?
                }
            },
        }
        Ok(Self { revision, intent })
    }
}

impl From<(ContainerUiState, &Pending)> for ContainerUiState {
    fn from((mut snapshot, pending): (ContainerUiState, &Pending)) -> Self {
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
                if *operation == ContainerChangeOperation::Start && !bool::from(&snapshot) {
                    snapshot.starting = true;
                }
                if *operation == ContainerChangeOperation::Remove {
                    snapshot.containers.retain(|entry| !ids.contains(&entry.id));
                    return snapshot;
                }
                for entry in &mut snapshot.containers {
                    if !ids.contains(&entry.id) {
                        continue;
                    }
                    if *operation == ContainerChangeOperation::Start
                        && matches!(entry.state.as_str(), "running" | "restarting" | "paused")
                    {
                        continue;
                    }
                    entry.state = match operation {
                        ContainerChangeOperation::Start => "starting",
                        ContainerChangeOperation::Stop => "stopping",
                        ContainerChangeOperation::Restart => "restarting",
                        ContainerChangeOperation::Remove => unreachable!(),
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
        operation: ContainerChangeOperation,
    },
}
