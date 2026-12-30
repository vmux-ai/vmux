use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{RecordRecent, UiEvent};

use crate::state::{
    VaultConnectCloudRequest, VaultConnectGithubRequest, VaultConnectionProvider, VaultDestination,
    VaultDestinationSelectRequest, VaultOwnerSelectRequest, VaultPrivacyRequest,
    VaultProviderSelectRequest, VaultRepositoryNameRequest, VaultRepositorySelectRequest,
};

use super::super::undo::VaultRecentTarget;
use super::{VaultSubscriber, VaultWorkflow};

pub(in crate::host) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(select_provider)
            .add_observer(select_destination)
            .add_observer(select_owner)
            .add_observer(set_repository_name)
            .add_observer(select_repository)
            .add_observer(set_privacy);
    }
}

fn select_provider(
    trigger: On<UiEvent<VaultProviderSelectRequest>>,
    mut subscribers: Query<(&VaultSubscriber, &mut VaultWorkflow)>,
    mut commands: Commands,
) {
    let webview = trigger.event_target();
    let provider = trigger.event().payload.provider;
    let Ok((subscriber, mut workflow)) = subscribers.get_mut(webview) else {
        return;
    };
    workflow.state.provider = Some(provider);
    workflow.state.destination = VaultDestination::Create;
    workflow.state.selected_repository.clear();
    if provider == VaultConnectionProvider::Github {
        if subscriber.state.vault.github_owner.is_empty() {
            commands.trigger(UiEvent {
                page: webview,
                payload: VaultConnectGithubRequest,
            });
        }
        return;
    }
    workflow.state.repository_name = "vmux-vault".to_string();
    commands.trigger(UiEvent {
        page: webview,
        payload: VaultConnectCloudRequest {
            provider: <&str>::from(provider).to_string(),
        },
    });
}

fn select_destination(
    trigger: On<UiEvent<VaultDestinationSelectRequest>>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    let Ok(mut workflow) = workflows.get_mut(trigger.event_target()) else {
        return;
    };
    workflow.state.destination = trigger.event().payload.destination;
}

fn select_owner(
    trigger: On<UiEvent<VaultOwnerSelectRequest>>,
    mut subscribers: Query<(&VaultSubscriber, &mut VaultWorkflow)>,
) {
    let Ok((subscriber, mut workflow)) = subscribers.get_mut(trigger.event_target()) else {
        return;
    };
    let owner = &trigger.event().payload.owner;
    if !subscriber.state.vault.github_owners.contains(owner) {
        return;
    }
    workflow.state.selected_owner.clone_from(owner);
    workflow.state.repository_name = VaultRepositoryNameRequest::from((
        owner.as_str(),
        subscriber.state.vault.repositories.as_slice(),
    ))
    .name;
    workflow.state.selected_repository.clear();
}

fn set_repository_name(
    trigger: On<UiEvent<VaultRepositoryNameRequest>>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    let Ok(mut workflow) = workflows.get_mut(trigger.event_target()) else {
        return;
    };
    workflow
        .state
        .repository_name
        .clone_from(&trigger.event().payload.name);
}

fn select_repository(
    trigger: On<UiEvent<VaultRepositorySelectRequest>>,
    mut workflows: Query<&mut VaultWorkflow>,
    mut recents: MessageWriter<RecordRecent<String, VaultRecentTarget>>,
) {
    let Ok(mut workflow) = workflows.get_mut(trigger.event_target()) else {
        return;
    };
    let repository = &trigger.event().payload.repository;
    workflow.state.selected_repository.clone_from(repository);
    if !repository.trim().is_empty() {
        let provider = workflow
            .state
            .provider
            .map_or("vault", <&str>::from)
            .to_string();
        recents.write(RecordRecent {
            key: repository.clone(),
            value: VaultRecentTarget {
                provider,
                target: repository.clone(),
            },
        });
    }
}

fn set_privacy(
    trigger: On<UiEvent<VaultPrivacyRequest>>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    let Ok(mut workflow) = workflows.get_mut(trigger.event_target()) else {
        return;
    };
    workflow.state.private = trigger.event().payload.private;
}
