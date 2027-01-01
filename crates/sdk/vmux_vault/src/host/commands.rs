use bevy_ecs::prelude::*;

use crate::state::{Destination, OperationState};

use super::requests::{
    CommandInvocation, DestinationSelectRequest, GenerateRecoveryKeyRequest, RefreshRequest,
    SyncRequest,
};
use super::{Session, VaultWorkflow};

pub(super) fn dispatch(
    mut commands: PopulatedMessageReader<CommandInvocation>,
    sessions: Query<(&Session, &VaultWorkflow)>,
    mut refresh: MessageWriter<RefreshRequest>,
    mut sync: MessageWriter<SyncRequest>,
    mut generate_recovery: MessageWriter<GenerateRecoveryKeyRequest>,
    mut destination: MessageWriter<DestinationSelectRequest>,
) {
    for invocation in commands.read() {
        let target = invocation.target;
        let Ok((session, workflow)) = sessions.get(target) else {
            continue;
        };
        let pending = session
            .state
            .operation
            .as_ref()
            .is_some_and(|op| !matches!(op.state, OperationState::Completed(_)));
        match invocation.id.as_str() {
            "vault_refresh" => {
                refresh.write(RefreshRequest {
                    target,
                    load_repositories: false,
                });
            }
            "vault_sync" if workflow.state.connected && !pending => {
                sync.write(SyncRequest { target });
            }
            "vault_generate_recovery_key"
                if session.state.vault.unlocked
                    && !session.state.vault.recovery_enabled
                    && session.state.generated_recovery_key.is_empty()
                    && !pending =>
            {
                generate_recovery.write(GenerateRecoveryKeyRequest { target });
            }
            "vault_destination_create" if !workflow.state.connected => {
                destination.write(DestinationSelectRequest {
                    target,
                    destination: Destination::Create,
                });
            }
            "vault_destination_existing" if !workflow.state.connected => {
                destination.write(DestinationSelectRequest {
                    target,
                    destination: Destination::Existing,
                });
            }
            _ => {}
        }
    }
}
