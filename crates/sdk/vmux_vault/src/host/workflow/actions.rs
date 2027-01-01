use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use crate::state::{ConnectionProvider, OperationState};

use super::super::requests::{
    ChooseCloudFolderRequest, ConnectRequest, CreateCloudFolderRequest, CreateRecoveryKeyRequest,
    CreateRequest, RecoveryConfirmationRequest, RecoveryInputRequest, UnlockRecoveryKeyRequest,
    WorkflowConnectRequest, WorkflowCreateRequest,
};
use super::{Session, VaultWorkflow, WorkflowSet};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (create, connect, confirm_recovery, set_recovery_input).in_set(WorkflowSet),
        );
    }
}

fn create(
    mut requests: PopulatedMessageReader<WorkflowCreateRequest>,
    workflows: Query<(&Session, &VaultWorkflow)>,
    mut create_repo: MessageWriter<CreateRequest>,
    mut create_cloud: MessageWriter<CreateCloudFolderRequest>,
) {
    for request in requests.read() {
        let target = request.target;
        let Ok((subscriber, workflow)) = workflows.get(target) else {
            continue;
        };
        if subscriber
            .state
            .operation
            .as_ref()
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)))
        {
            continue;
        }
        let name = workflow.state.repository_name.trim();
        if name.is_empty() {
            continue;
        }
        match workflow.state.provider {
            Some(ConnectionProvider::Github) if !workflow.state.selected_owner.is_empty() => {
                create_repo.write(CreateRequest {
                    target,
                    repository: format!("{}/{}", workflow.state.selected_owner, name),
                    private: workflow.state.private,
                });
            }
            Some(_) if !subscriber.state.cloud_root.is_empty() => {
                create_cloud.write(CreateCloudFolderRequest {
                    target,
                    root: subscriber.state.cloud_root.clone(),
                    folder_name: name.to_string(),
                });
            }
            _ => {}
        }
    }
}

fn connect(
    mut requests: PopulatedMessageReader<WorkflowConnectRequest>,
    workflows: Query<(&Session, &VaultWorkflow)>,
    mut connect_repo: MessageWriter<ConnectRequest>,
    mut choose_cloud: MessageWriter<ChooseCloudFolderRequest>,
) {
    for request in requests.read() {
        let target = request.target;
        let Ok((subscriber, workflow)) = workflows.get(target) else {
            continue;
        };
        if subscriber
            .state
            .operation
            .as_ref()
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)))
        {
            continue;
        }
        match workflow.state.provider {
            Some(ConnectionProvider::Github) if !workflow.state.selected_repository.is_empty() => {
                connect_repo.write(ConnectRequest {
                    target,
                    repository: workflow.state.selected_repository.clone(),
                });
            }
            Some(_) if !subscriber.state.cloud_root.is_empty() => {
                choose_cloud.write(ChooseCloudFolderRequest {
                    target,
                    root: subscriber.state.cloud_root.clone(),
                });
            }
            _ => {}
        }
    }
}

fn confirm_recovery(
    mut requests: PopulatedMessageReader<RecoveryConfirmationRequest>,
    mut sessions: Query<(&Session, &mut VaultWorkflow)>,
    mut create_recovery: MessageWriter<CreateRecoveryKeyRequest>,
) {
    for request in requests.read() {
        let target = request.target;
        let Ok((subscriber, mut workflow)) = sessions.get_mut(target) else {
            continue;
        };
        workflow
            .state
            .recovery_confirmation
            .clone_from(&request.value);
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
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)));
        if !pending && workflow.state.recovery_confirmation_matches {
            create_recovery.write(CreateRecoveryKeyRequest { target });
        }
    }
}

fn set_recovery_input(
    mut requests: PopulatedMessageReader<RecoveryInputRequest>,
    mut sessions: Query<(&Session, &mut VaultWorkflow)>,
    mut unlock_recovery: MessageWriter<UnlockRecoveryKeyRequest>,
) {
    for request in requests.read() {
        let target = request.target;
        let Ok((subscriber, mut workflow)) = sessions.get_mut(target) else {
            continue;
        };
        workflow.state.recovery_input.clone_from(&request.value);
        workflow.state.recovery_input_complete =
            String::try_from(super::WorkflowHelpers(&workflow.state.recovery_input)).is_ok();
        let pending = subscriber
            .state
            .operation
            .as_ref()
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)));
        if !pending && workflow.state.recovery_input_complete {
            unlock_recovery.write(UnlockRecoveryKeyRequest {
                target,
                recovery_key: workflow.state.recovery_input.clone(),
            });
        }
    }
}
