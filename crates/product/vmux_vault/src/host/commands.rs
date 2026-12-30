use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};

use crate::state::{
    VaultDestination, VaultDestinationSelectRequest, VaultGenerateRecoveryKeyRequest,
    VaultOperationState, VaultRefreshRequest, VaultSyncRequest,
};

use super::{VaultSubscriber, VaultWorkflow};

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                VaultRefreshBinding::COMMAND_BINDING,
                VaultSyncBinding::COMMAND_BINDING,
                VaultGenerateRecoveryKeyBinding::COMMAND_BINDING,
                VaultDestinationCreateBinding::COMMAND_BINDING,
                VaultDestinationExistingBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(refresh)
        .add_observer(sync)
        .add_observer(generate_recovery_key)
        .add_observer(select_destination_create)
        .add_observer(select_destination_existing);
    }
}

#[vmux_manifest::command::command]
struct VaultRefreshBinding;

#[vmux_manifest::command::command]
struct VaultSyncBinding;

#[vmux_manifest::command::command]
struct VaultGenerateRecoveryKeyBinding;

#[vmux_manifest::command::command]
struct VaultDestinationCreateBinding;

#[vmux_manifest::command::command]
struct VaultDestinationExistingBinding;

fn refresh(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<VaultRefreshBinding>>,
    subscribers: Query<(), With<VaultSubscriber>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    if !subscribers.contains(page) {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: VaultRefreshRequest {
            load_repositories: false,
        },
    });
}

fn sync(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<VaultSyncBinding>>,
    subscribers: Query<(&VaultSubscriber, &VaultWorkflow)>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok((subscriber, workflow)) = subscribers.get(page) else {
        return;
    };
    let pending = subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)));
    if !workflow.state.connected || pending {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: VaultSyncRequest,
    });
}

fn generate_recovery_key(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<VaultGenerateRecoveryKeyBinding>>,
    subscribers: Query<&VaultSubscriber>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(subscriber) = subscribers.get(page) else {
        return;
    };
    let pending = subscriber
        .state
        .operation
        .as_ref()
        .is_some_and(|op| !matches!(op.state, VaultOperationState::Completed(_)));
    let vault = &subscriber.state.vault;
    if !vault.unlocked
        || vault.recovery_enabled
        || !subscriber.state.generated_recovery_key.is_empty()
        || pending
    {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: VaultGenerateRecoveryKeyRequest,
    });
}

fn select_destination_create(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<VaultDestinationCreateBinding>>,
    subscribers: Query<&VaultWorkflow, With<VaultSubscriber>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(workflow) = subscribers.get(page) else {
        return;
    };
    if workflow.state.connected {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: VaultDestinationSelectRequest {
            destination: VaultDestination::Create,
        },
    });
}

fn select_destination_existing(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<VaultDestinationExistingBinding>>,
    subscribers: Query<&VaultWorkflow, With<VaultSubscriber>>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(workflow) = subscribers.get(page) else {
        return;
    };
    if workflow.state.connected {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: VaultDestinationSelectRequest {
            destination: VaultDestination::Existing,
        },
    });
}
