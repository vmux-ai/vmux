use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use vmux_contract::{OpenPolicy, OpenRequest};
use vmux_ecs::{MessageMapPlugin, UiStateMapPlugin};
use vmux_manifest::command::MappedCommandPlugin;
use vmux_vault::{AuthorizationUrlRequested, COMMAND_IDS, CommandInvocation, SessionState};

use super::contract::VaultUiState;

mod operations;
mod workflow;

pub(super) struct VaultEventBridgePlugin;

impl Plugin for VaultEventBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            operations::OperationsBridgePlugin,
            workflow::WorkflowBridgePlugin,
            UiStateMapPlugin::<SessionState, VaultUiState>::default(),
            MessageMapPlugin::<AuthorizationUrlRequested, OpenRequest> {
                map: |request| {
                    Some(OpenRequest {
                        url: Some(request.url.clone()),
                        policy: OpenPolicy::ReplaceStartup,
                    })
                },
            },
            MappedCommandPlugin::<CommandInvocation, crate::plugin::Feature> {
                ids: COMMAND_IDS,
                map: |invocation| {
                    Some(CommandInvocation {
                        target: invocation.caller,
                        id: invocation.id.clone(),
                    })
                },
                owner: PhantomData,
            },
        ));
    }
}
