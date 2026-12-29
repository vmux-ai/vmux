use dioxus::prelude::*;
use vmux_ui::hooks::{EventListenerError, send};

use crate::event::{
    ContainerChangeOperation, ContainerChangeRemoveRequest, ContainerChangeRestartRequest,
    ContainerChangeStartRequest, ContainerChangeStopRequest, ContainerStartRequest,
    ContainerStopRequest, ContainerUiState,
};

impl ContainerUiState {
    pub(super) fn vm_state(&self) -> &'static str {
        if self.stopping || self.phase == "stopping" {
            return "stopping";
        }
        if self.starting || self.phase == "created" {
            return "starting";
        }
        if self.phase == "failed" {
            return "dead";
        }
        if self.running && !self.ready && self.phase != "ready" {
            return "starting";
        }
        if self.running {
            return "running";
        }
        "exited"
    }

    pub(super) fn available(&self) -> bool {
        (self.ready || (self.running && self.phase == "ready"))
            && !self.stopping
            && self.phase != "stopping"
    }
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub(super) state: Signal<ContainerUiState>,
    pending: Signal<Option<Pending>>,
    error: Signal<String>,
}

impl Controls {
    pub(super) fn use_state(state: Signal<ContainerUiState>) -> Self {
        Self {
            state,
            pending: use_signal(|| None),
            error: use_signal(String::new),
        }
    }

    pub(super) fn current() -> Self {
        use_context()
    }

    pub(super) fn snapshot(self) -> ContainerUiState {
        let mut snapshot = (self.state)();
        if let Some(pending) = (self.pending)() {
            snapshot = ContainerUiState::from((snapshot, &pending));
        }
        if !(self.error)().is_empty() {
            snapshot.error = (self.error)();
        }
        snapshot
    }

    pub(super) fn reconcile(mut self) {
        let snapshot = (self.state)();
        let done = self.pending.peek().as_ref().is_some_and(|pending| {
            if snapshot.control_revision == pending.revision {
                return false;
            }
            if !snapshot.control_error.is_empty() || !snapshot.inventory_error.is_empty() {
                return true;
            }
            match &pending.intent {
                Intent::Start => snapshot.ready,
                Intent::Stop => !snapshot.running,
                Intent::Containers { .. } => {
                    !snapshot.available()
                        || (snapshot.inventory_ready
                            && snapshot.inventory_error.is_empty()
                            && snapshot.inventory_revision == snapshot.engine_revision)
                }
            }
        });
        if done {
            self.pending.set(None);
        }
    }

    pub(super) fn request(mut self, intent: Intent) {
        let replace = matches!(intent, Intent::Stop) && self.starting();
        if !replace && (self.pending.peek().is_some() || self.state.peek().busy) {
            return;
        }
        self.error.set(String::new());
        match Pending::try_from((self.state.peek().control_revision, intent)) {
            Ok(pending) => self.pending.set(Some(pending)),
            Err(error) => {
                self.pending.set(None);
                self.error.set(error.to_string());
            }
        }
    }

    pub(super) fn engine_busy(self) -> bool {
        self.state.read().busy
            || self
                .pending
                .read()
                .as_ref()
                .is_some_and(|pending| matches!(pending.intent, Intent::Start | Intent::Stop))
    }

    pub(super) fn starting(self) -> bool {
        self.state.read().starting
            || self.pending.read().as_ref().is_some_and(|pending| {
                matches!(
                    pending.intent,
                    Intent::Start
                        | Intent::Containers {
                            operation: ContainerChangeOperation::Start,
                            ..
                        }
                )
            })
    }

    pub(super) fn containers(self, ids: Vec<String>, operation: ContainerChangeOperation) {
        if ids.is_empty() {
            return;
        }
        self.request(Intent::Containers { ids, operation });
    }
}

#[derive(Clone)]
struct Pending {
    revision: u64,
    intent: Intent,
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
                    !snapshot.available()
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
                if *operation == ContainerChangeOperation::Start && !snapshot.available() {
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
                    if *operation == ContainerChangeOperation::Start && entry.running() {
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
