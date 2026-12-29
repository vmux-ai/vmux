use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;

use crate::state::{
    VaultChooseCloudFolderRequest, VaultConnectRequest, VaultConnectionProvider,
    VaultCreateCloudFolderRequest, VaultCreateRecoveryKeyRequest, VaultCreateRequest,
    VaultOperationState, VaultRecoveryConfirmationRequest, VaultRecoveryInputRequest,
    VaultUnlockRecoveryKeyRequest, VaultWorkflowConnectRequest, VaultWorkflowCreateRequest,
};

use super::{VaultSubscriber, VaultWorkflow};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(create)
            .add_observer(connect)
            .add_observer(confirm_recovery)
            .add_observer(set_recovery_input);
    }
}

fn create(
    trigger: On<UiEvent<VaultWorkflowCreateRequest>>,
    workflows: Query<(&VaultSubscriber, &VaultWorkflow)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((subscriber, workflow)) = workflows.get(webview) else {
        return;
    };
    if subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)))
    {
        return;
    }
    let name = workflow.state.repository_name.trim();
    if name.is_empty() {
        return;
    }
    match workflow.state.provider {
        Some(VaultConnectionProvider::Github) if !workflow.state.selected_owner.is_empty() => {
            commands.trigger(UiEvent {
                page: webview,
                payload: VaultCreateRequest {
                    repository: format!("{}/{}", workflow.state.selected_owner, name),
                    private: workflow.state.private,
                },
            });
        }
        Some(_) if !subscriber.state.cloud_root.is_empty() => {
            commands.trigger(UiEvent {
                page: webview,
                payload: VaultCreateCloudFolderRequest {
                    root: subscriber.state.cloud_root.clone(),
                    folder_name: name.to_string(),
                },
            });
        }
        _ => {}
    }
}

fn connect(
    trigger: On<UiEvent<VaultWorkflowConnectRequest>>,
    workflows: Query<(&VaultSubscriber, &VaultWorkflow)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((subscriber, workflow)) = workflows.get(webview) else {
        return;
    };
    if subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)))
    {
        return;
    }
    match workflow.state.provider {
        Some(VaultConnectionProvider::Github) if !workflow.state.selected_repository.is_empty() => {
            commands.trigger(UiEvent {
                page: webview,
                payload: VaultConnectRequest {
                    repository: workflow.state.selected_repository.clone(),
                },
            });
        }
        Some(_) if !subscriber.state.cloud_root.is_empty() => {
            commands.trigger(UiEvent {
                page: webview,
                payload: VaultChooseCloudFolderRequest {
                    root: subscriber.state.cloud_root.clone(),
                },
            });
        }
        _ => {}
    }
}

fn confirm_recovery(
    trigger: On<UiEvent<VaultRecoveryConfirmationRequest>>,
    mut subscribers: Query<(&VaultSubscriber, &mut VaultWorkflow)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((subscriber, mut workflow)) = subscribers.get_mut(webview) else {
        return;
    };
    workflow
        .state
        .recovery_confirmation
        .clone_from(&trigger.event().payload.value);
    let confirmation = String::try_from(super::WorkflowHelpers(
        &workflow.state.recovery_confirmation,
    ))
    .ok();
    workflow.state.recovery_confirmation_complete = confirmation.is_some();
    workflow.state.recovery_confirmation_matches = confirmation.is_some()
        && confirmation
            == String::try_from(super::WorkflowHelpers(
                &subscriber.state.generated_recovery_key,
            ))
            .ok();
    let pending = subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)));
    if !pending && workflow.state.recovery_confirmation_matches {
        commands.trigger(UiEvent {
            page: webview,
            payload: VaultCreateRecoveryKeyRequest,
        });
    }
}

fn set_recovery_input(
    trigger: On<UiEvent<VaultRecoveryInputRequest>>,
    mut subscribers: Query<(&VaultSubscriber, &mut VaultWorkflow)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let Ok((subscriber, mut workflow)) = subscribers.get_mut(webview) else {
        return;
    };
    workflow
        .state
        .recovery_input
        .clone_from(&trigger.event().payload.value);
    workflow.state.recovery_input_complete =
        String::try_from(super::WorkflowHelpers(&workflow.state.recovery_input)).is_ok();
    let pending = subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)));
    if !pending && workflow.state.recovery_input_complete {
        commands.trigger(UiEvent {
            page: webview,
            payload: VaultUnlockRecoveryKeyRequest {
                recovery_key: workflow.state.recovery_input.clone(),
            },
        });
    }
}
