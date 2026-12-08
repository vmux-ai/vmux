use std::path::PathBuf;
use std::sync::Arc;
use std::task::Waker;

use agent_client_protocol::schema::v1::SessionUpdate;
use bevy_ecs::prelude::Component;
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{AcpSessionConfig, AgentRunStatus, ServiceMessage, SharedEvent};
use vmux_api::session::RemoteApproval;

use super::projection::ApprovalDetailsRequest;
use crate::driver::acp::{AcpConfigStateInput, AcpSelectedConfigInput, AcpShared};

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpSessionConfigs(pub(crate) Vec<AcpSessionConfig>);

pub(super) struct AcpSessionConfigsMut<'a>(pub(super) &'a mut AcpSessionConfigs);

impl AcpSessionConfigsMut<'_> {
    pub(super) fn apply_state(&mut self, input: AcpConfigStateInput) -> bool {
        let next = AcpSessionConfigs::from_acp(&input.config_options, input.modes.as_ref());
        if *self.0 == next {
            return false;
        }
        *self.0 = next;
        true
    }

    pub(super) fn apply_selected(&mut self, input: AcpSelectedConfigInput) -> bool {
        let mut changed = false;
        if !input.config_options.is_empty() {
            let legacy = self
                .0
                .0
                .iter()
                .find(|config| config.config_id.is_none())
                .cloned();
            let mut next = AcpSessionConfigs::from_acp(&input.config_options, None);
            if !next
                .0
                .iter()
                .any(|config| config.category.as_deref() == Some("mode"))
                && let Some(legacy) = legacy
            {
                next.0.push(legacy);
            }
            if *self.0 != next {
                *self.0 = next;
                changed = true;
            }
        }
        let Some(config) = self
            .0
            .0
            .iter_mut()
            .find(|config| config.config_id.as_deref() == input.config_id.as_deref())
        else {
            return changed;
        };
        if config.current_value == input.value
            || !config
                .values
                .iter()
                .any(|option| option.value == input.value)
        {
            return changed;
        }
        config.current_value = input.value;
        true
    }
}

#[derive(Clone, Default)]
pub(crate) struct AcpSelectionSnapshot {
    pub(crate) configs: Vec<AcpSessionConfig>,
}

pub(crate) struct AcpWake(mpsc::UnboundedSender<()>);

impl AcpWake {
    pub(crate) fn waker(wake: mpsc::UnboundedSender<()>) -> Waker {
        Waker::from(Arc::new(Self(wake)))
    }
}

impl std::task::Wake for AcpWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

#[derive(Component)]
pub(crate) struct AcpSessionShared(pub(crate) Arc<AcpShared>);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcpSessionCwd(pub(crate) PathBuf);

pub(super) struct AcpSessionCwdMut<'a>(pub(super) &'a mut AcpSessionCwd);

impl AcpSessionCwdMut<'_> {
    pub(super) fn rebind(&mut self, cwd: PathBuf) -> Result<PathBuf, String> {
        let cwd = cwd
            .canonicalize()
            .map_err(|error| format!("invalid workspace directory: {error}"))?;
        if !cwd.is_dir() {
            return Err("workspace path is not a directory".to_string());
        }
        self.0.0 = cwd.clone();
        Ok(cwd)
    }
}

pub(crate) enum AcpProjectionEvent {
    BeginHistoryReplay,
    SessionUpdate(Box<SessionUpdate>),
    FinishHistoryReplay { loaded: bool },
    RequestSnapshot,
    ApprovalDetails(ApprovalDetailsRequest),
    AgentInfo(String),
    ConfigState(AcpConfigStateInput),
    SelectedConfig(AcpSelectedConfigInput),
    Status(AgentRunStatus),
    ApprovalRequested(RemoteApproval),
    ApprovalResolved(String),
    SelectionSnapshot(oneshot::Sender<AcpSelectionSnapshot>),
    Startup(bool),
}

#[derive(Component, Default)]
pub(crate) struct AcpAgentName(pub(crate) Option<String>);

#[derive(Component)]
pub(crate) struct AcpRunState(pub(crate) AgentRunStatus);

pub(super) struct AcpRunStateMut<'a>(pub(super) &'a mut AcpRunState);

impl AcpRunStateMut<'_> {
    pub(super) fn apply(
        &mut self,
        sid: &str,
        status: AgentRunStatus,
        approval: &mut AcpApprovalState,
        shared: &AcpShared,
    ) {
        if let AgentRunStatus::Errored(message) = &status {
            tracing::warn!(target: "acp", sid = %sid, "{message}");
        }
        if !matches!(status, AgentRunStatus::Streaming) {
            approval.0 = None;
            approval.1.clear();
        }
        self.0.0 = status.clone();
        shared.emit(ServiceMessage::Shared(SharedEvent::AgentRunStatusChanged {
            sid: sid.to_string(),
            status,
        }));
    }
}

#[derive(Component, Default)]
pub(crate) struct AcpApprovalState(
    pub(crate) Option<RemoteApproval>,
    pub(crate) std::collections::VecDeque<RemoteApproval>,
);

pub(super) struct AcpApprovalStateMut<'a>(pub(super) &'a mut AcpApprovalState);

impl AcpApprovalStateMut<'_> {
    pub(super) fn request(&mut self, sid: &str, next: RemoteApproval, shared: &AcpShared) {
        if self.0.0.is_none() {
            self.0.0 = Some(next.clone());
            shared.emit(ServiceMessage::Shared(SharedEvent::AgentAwaitingApproval {
                sid: sid.to_string(),
                call_id: next.call_id,
                name: next.name,
                args: next.args,
            }));
        } else {
            self.0.1.push_back(next);
        }
    }

    pub(super) fn resolve(&mut self, sid: &str, call_id: String, shared: &AcpShared) {
        if self
            .0
            .0
            .as_ref()
            .is_some_and(|pending| pending.call_id == call_id)
        {
            self.0.0 = self.0.1.pop_front();
            shared.emit(ServiceMessage::Shared(SharedEvent::AgentApprovalResolved {
                sid: sid.to_string(),
                call_id,
            }));
            if let Some(next) = self.0.0.clone() {
                shared.emit(ServiceMessage::Shared(SharedEvent::AgentAwaitingApproval {
                    sid: sid.to_string(),
                    call_id: next.call_id,
                    name: next.name,
                    args: next.args,
                }));
            }
        } else if let Some(pos) = self.0.1.iter().position(|item| item.call_id == call_id) {
            self.0.1.remove(pos);
            shared.emit(ServiceMessage::Shared(SharedEvent::AgentApprovalResolved {
                sid: sid.to_string(),
                call_id,
            }));
        }
    }
}

#[derive(Component, Default)]
pub(crate) struct AcpHistoryReplay {
    pub(crate) active: bool,
}
