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
        if let Some(pending) = (self.pending)()
            && !pending.finished(&snapshot)
        {
            pending.intent.preview(&mut snapshot);
        }
        if !(self.error)().is_empty() {
            snapshot.error = (self.error)();
        }
        snapshot
    }

    pub(super) fn reconcile(mut self) {
        let snapshot = (self.state)();
        let done = self
            .pending
            .peek()
            .as_ref()
            .is_some_and(|pending| pending.finished(&snapshot));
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
        self.pending.set(Some(Pending {
            revision: self.state.peek().control_revision,
            intent: intent.clone(),
        }));
        if let Err(error) = intent.send() {
            self.pending.set(None);
            self.error.set(error.to_string());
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

impl Pending {
    fn finished(&self, snapshot: &ContainerUiState) -> bool {
        if snapshot.control_revision == self.revision {
            return false;
        }
        if !snapshot.control_error.is_empty() || !snapshot.inventory_error.is_empty() {
            return true;
        }
        match &self.intent {
            Intent::Start => snapshot.ready,
            Intent::Stop => !snapshot.running,
            Intent::Containers { .. } => {
                !snapshot.available()
                    || (snapshot.inventory_ready
                        && snapshot.inventory_error.is_empty()
                        && snapshot.inventory_revision == snapshot.engine_revision)
            }
        }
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

impl Intent {
    fn send(&self) -> Result<(), EventListenerError> {
        match self {
            Self::Start => send(&ContainerStartRequest),
            Self::Stop => send(&ContainerStopRequest),
            Self::Containers { ids, operation } => match operation {
                ContainerChangeOperation::Start => {
                    send(&ContainerChangeStartRequest { ids: ids.clone() })
                }
                ContainerChangeOperation::Stop => {
                    send(&ContainerChangeStopRequest { ids: ids.clone() })
                }
                ContainerChangeOperation::Restart => {
                    send(&ContainerChangeRestartRequest { ids: ids.clone() })
                }
                ContainerChangeOperation::Remove => {
                    send(&ContainerChangeRemoveRequest { ids: ids.clone() })
                }
            },
        }
    }

    fn preview(&self, snapshot: &mut ContainerUiState) {
        snapshot.busy = true;
        if snapshot.error == snapshot.control_error {
            snapshot.error.clear();
        }
        match self {
            Self::Start => snapshot.starting = true,
            Self::Stop => {
                snapshot.starting = false;
                snapshot.stopping = true;
            }
            Self::Containers { ids, operation } => {
                if *operation == ContainerChangeOperation::Start && !snapshot.available() {
                    snapshot.starting = true;
                }
                if *operation == ContainerChangeOperation::Remove {
                    snapshot.containers.retain(|entry| !ids.contains(&entry.id));
                    return;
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
    }
}
