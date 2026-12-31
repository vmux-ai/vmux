use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::{Wake, Waker};

use agent_client_protocol::schema::v1::SessionUpdate;
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, On, Query};
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{AcpSessionConfig, AgentRunStatus, ServiceMessage, SharedEvent};
use vmux_api::session::RemoteApproval;
use vmux_contract::session::SessionId;
use vmux_ecs::channel::ChannelReceived;

use super::projection::ApprovalDetailsRequest;
use super::{AcpStartupFailed, AcpStartupReady};
use crate::acp::transport::{AcpConfigStateInput, AcpSelectedConfigInput, AcpShared};

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(project_config)
            .add_observer(project_status)
            .add_observer(project_approval);
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AcpSessionConfigs(pub(crate) Vec<AcpSessionConfig>);

#[derive(Clone, Default)]
pub(crate) struct AcpSelectionSnapshot {
    pub(crate) configs: Vec<AcpSessionConfig>,
}

pub(crate) struct AcpWake(pub(crate) mpsc::UnboundedSender<()>);

impl From<AcpWake> for Waker {
    fn from(wake: AcpWake) -> Self {
        Self::from(Arc::new(wake))
    }
}

impl Wake for AcpWake {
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

#[derive(Component, Default)]
pub(crate) struct AcpApprovalState(
    pub(crate) Option<RemoteApproval>,
    pub(crate) VecDeque<RemoteApproval>,
);

#[derive(Component, Default)]
pub(crate) struct AcpHistoryReplay {
    pub(crate) active: bool,
}

fn project_config(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut sessions: Query<(&SessionId, &AcpSessionShared, &mut AcpSessionConfigs)>,
) {
    let handled = matches!(
        trigger.event().item.as_ref(),
        Some(
            AcpProjectionEvent::ConfigState(_)
                | AcpProjectionEvent::SelectedConfig(_)
                | AcpProjectionEvent::SelectionSnapshot(_)
        )
    );
    if !handled {
        return;
    }
    let entity = trigger.event().entity;
    let Some(event) = trigger.event_mut().item.take() else {
        return;
    };
    let Ok((sid, shared, mut configs)) = sessions.get_mut(entity) else {
        return;
    };
    match event {
        AcpProjectionEvent::ConfigState(input) => {
            let next =
                AcpSessionConfigs::from((input.config_options.as_slice(), input.modes.as_ref()));
            if *configs == next {
                return;
            }
            *configs = next;
            let _ = shared
                .0
                .stream_tx
                .send(ServiceMessage::AcpSessionConfigState {
                    sid: sid.0.clone(),
                    configs: configs.0.clone(),
                });
        }
        AcpProjectionEvent::SelectedConfig(input) => {
            let mut changed = false;
            if !input.config_options.is_empty() {
                let legacy = configs
                    .0
                    .iter()
                    .find(|config| config.config_id.is_none())
                    .cloned();
                let mut next = AcpSessionConfigs::from((input.config_options.as_slice(), None));
                if !next
                    .0
                    .iter()
                    .any(|config| config.category.as_deref() == Some("mode"))
                    && let Some(legacy) = legacy
                {
                    next.0.push(legacy);
                }
                if *configs != next {
                    *configs = next;
                    changed = true;
                }
            }
            if let Some(config) = configs
                .0
                .iter_mut()
                .find(|config| config.config_id.as_deref() == input.config_id.as_deref())
                && config.current_value != input.value
                && config
                    .values
                    .iter()
                    .any(|option| option.value == input.value)
            {
                config.current_value = input.value;
                changed = true;
            }
            if !changed {
                return;
            }
            let _ = shared
                .0
                .stream_tx
                .send(ServiceMessage::AcpSessionConfigState {
                    sid: sid.0.clone(),
                    configs: configs.0.clone(),
                });
        }
        AcpProjectionEvent::SelectionSnapshot(response) => {
            let _ = response.send(AcpSelectionSnapshot {
                configs: configs.0.clone(),
            });
        }
        _ => {}
    }
}

fn project_status(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut sessions: Query<(
        &SessionId,
        &AcpSessionShared,
        &mut AcpAgentName,
        &mut AcpRunState,
        &mut AcpApprovalState,
    )>,
    mut commands: Commands,
) {
    let handled = matches!(
        trigger.event().item.as_ref(),
        Some(
            AcpProjectionEvent::AgentInfo(_)
                | AcpProjectionEvent::Status(_)
                | AcpProjectionEvent::Startup(_)
        )
    );
    if !handled {
        return;
    }
    let entity = trigger.event().entity;
    let Some(event) = trigger.event_mut().item.take() else {
        return;
    };
    if let AcpProjectionEvent::Startup(ready) = event {
        if ready {
            commands
                .entity(entity)
                .remove::<AcpStartupFailed>()
                .insert(AcpStartupReady);
        } else {
            commands
                .entity(entity)
                .remove::<AcpStartupReady>()
                .insert(AcpStartupFailed);
        }
        return;
    }
    let Ok((sid, shared, mut agent_name, mut run_state, mut approval)) = sessions.get_mut(entity)
    else {
        return;
    };
    match event {
        AcpProjectionEvent::AgentInfo(name) => {
            agent_name.0 = Some(name.clone());
            let _ = shared
                .0
                .stream_tx
                .send(ServiceMessage::Shared(SharedEvent::AcpAgentInfo {
                    sid: sid.0.clone(),
                    name,
                }));
        }
        AcpProjectionEvent::Status(status) => {
            if let AgentRunStatus::Errored(message) = &status {
                tracing::warn!(target: "acp", sid = %sid.0, "{message}");
            }
            if !matches!(status, AgentRunStatus::Streaming) {
                approval.0 = None;
                approval.1.clear();
            }
            run_state.0 = status.clone();
            let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                SharedEvent::AgentRunStatusChanged {
                    sid: sid.0.clone(),
                    status,
                },
            ));
        }
        _ => {}
    }
}

fn project_approval(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut sessions: Query<(&SessionId, &AcpSessionShared, &mut AcpApprovalState)>,
) {
    let handled = matches!(
        trigger.event().item.as_ref(),
        Some(AcpProjectionEvent::ApprovalRequested(_) | AcpProjectionEvent::ApprovalResolved(_))
    );
    if !handled {
        return;
    }
    let entity = trigger.event().entity;
    let Some(event) = trigger.event_mut().item.take() else {
        return;
    };
    let Ok((sid, shared, mut approval)) = sessions.get_mut(entity) else {
        return;
    };
    match event {
        AcpProjectionEvent::ApprovalRequested(next) => {
            if approval.0.is_none() {
                approval.0 = Some(next.clone());
                let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                    SharedEvent::AgentAwaitingApproval {
                        sid: sid.0.clone(),
                        call_id: next.call_id,
                        name: next.name,
                        args: next.args,
                    },
                ));
            } else {
                approval.1.push_back(next);
            }
        }
        AcpProjectionEvent::ApprovalResolved(call_id) => {
            if approval
                .0
                .as_ref()
                .is_some_and(|pending| pending.call_id == call_id)
            {
                approval.0 = approval.1.pop_front();
                let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                    SharedEvent::AgentApprovalResolved {
                        sid: sid.0.clone(),
                        call_id,
                    },
                ));
                if let Some(next) = approval.0.clone() {
                    let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                        SharedEvent::AgentAwaitingApproval {
                            sid: sid.0.clone(),
                            call_id: next.call_id,
                            name: next.name,
                            args: next.args,
                        },
                    ));
                }
            } else if let Some(pos) = approval.1.iter().position(|item| item.call_id == call_id) {
                approval.1.remove(pos);
                let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                    SharedEvent::AgentApprovalResolved {
                        sid: sid.0.clone(),
                        call_id,
                    },
                ));
            }
        }
        _ => {}
    }
}
