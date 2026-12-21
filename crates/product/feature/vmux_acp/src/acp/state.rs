use std::path::PathBuf;
use std::sync::Arc;
use std::task::Waker;

use agent_client_protocol::schema::v1::SessionUpdate;
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Component, On, Query};
use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{AcpSessionConfig, AgentRunStatus, ServiceMessage, SharedEvent};
use vmux_api::session::RemoteApproval;
use vmux_ecs::channel::ChannelReceived;
use vmux_session::SessionId;

use super::projection::ApprovalDetailsRequest;
use super::{AcpStartupFailed, AcpStartupReady};
use crate::driver::acp::{AcpConfigStateInput, AcpSelectedConfigInput, AcpShared};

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
    pub(crate) std::collections::VecDeque<RemoteApproval>,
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
        vmux_ecs::channel::ChannelReceivedOps(trigger.event()).get(),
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
    let Some(event) = vmux_ecs::channel::ChannelReceivedMut(trigger.event_mut()).take() else {
        return;
    };
    let Ok((sid, shared, mut configs)) = sessions.get_mut(entity) else {
        return;
    };
    match event {
        AcpProjectionEvent::ConfigState(input) => {
            let next = AcpSessionConfigs::from_acp(&input.config_options, input.modes.as_ref());
            if *configs == next {
                return;
            }
            *configs = next;
            shared.0.emit(ServiceMessage::AcpSessionConfigState {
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
                let mut next = AcpSessionConfigs::from_acp(&input.config_options, None);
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
            shared.0.emit(ServiceMessage::AcpSessionConfigState {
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
        vmux_ecs::channel::ChannelReceivedOps(trigger.event()).get(),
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
    let Some(event) = vmux_ecs::channel::ChannelReceivedMut(trigger.event_mut()).take() else {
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
            shared
                .0
                .emit(ServiceMessage::Shared(SharedEvent::AcpAgentInfo {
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
            shared
                .0
                .emit(ServiceMessage::Shared(SharedEvent::AgentRunStatusChanged {
                    sid: sid.0.clone(),
                    status,
                }));
        }
        _ => {}
    }
}

fn project_approval(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut sessions: Query<(&SessionId, &AcpSessionShared, &mut AcpApprovalState)>,
) {
    let handled = matches!(
        vmux_ecs::channel::ChannelReceivedOps(trigger.event()).get(),
        Some(AcpProjectionEvent::ApprovalRequested(_) | AcpProjectionEvent::ApprovalResolved(_))
    );
    if !handled {
        return;
    }
    let entity = trigger.event().entity;
    let Some(event) = vmux_ecs::channel::ChannelReceivedMut(trigger.event_mut()).take() else {
        return;
    };
    let Ok((sid, shared, mut approval)) = sessions.get_mut(entity) else {
        return;
    };
    match event {
        AcpProjectionEvent::ApprovalRequested(next) => {
            if approval.0.is_none() {
                approval.0 = Some(next.clone());
                shared
                    .0
                    .emit(ServiceMessage::Shared(SharedEvent::AgentAwaitingApproval {
                        sid: sid.0.clone(),
                        call_id: next.call_id,
                        name: next.name,
                        args: next.args,
                    }));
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
                shared
                    .0
                    .emit(ServiceMessage::Shared(SharedEvent::AgentApprovalResolved {
                        sid: sid.0.clone(),
                        call_id,
                    }));
                if let Some(next) = approval.0.clone() {
                    shared
                        .0
                        .emit(ServiceMessage::Shared(SharedEvent::AgentAwaitingApproval {
                            sid: sid.0.clone(),
                            call_id: next.call_id,
                            name: next.name,
                            args: next.args,
                        }));
                }
            } else if let Some(pos) = approval.1.iter().position(|item| item.call_id == call_id) {
                approval.1.remove(pos);
                shared
                    .0
                    .emit(ServiceMessage::Shared(SharedEvent::AgentApprovalResolved {
                        sid: sid.0.clone(),
                        call_id,
                    }));
            }
        }
        _ => {}
    }
}
