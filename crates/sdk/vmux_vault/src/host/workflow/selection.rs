use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{RecentsSet, RecordRecent};

use crate::state::{ConnectionProvider, Destination};

use super::super::requests::{
    ConnectCloudRequest, ConnectGithubRequest, DestinationSelectRequest, OwnerSelectRequest,
    PrivacyRequest, ProviderSelectRequest, RepositoryNameRequest, RepositorySelectRequest,
};
use super::super::undo::RecentTarget;
use super::{Session, SuggestedRepositoryName, VaultWorkflow, WorkflowSet};

pub(in crate::host) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProviderSelectRequest>()
            .add_message::<DestinationSelectRequest>()
            .add_message::<OwnerSelectRequest>()
            .add_message::<RepositoryNameRequest>()
            .add_message::<RepositorySelectRequest>()
            .add_message::<PrivacyRequest>()
            .add_message::<ConnectGithubRequest>()
            .add_message::<ConnectCloudRequest>()
            .add_systems(
                Update,
                (
                    select_provider,
                    select_destination,
                    select_owner,
                    set_repository_name,
                    select_repository.before(RecentsSet::of::<String, RecentTarget>()),
                    set_privacy,
                )
                    .in_set(WorkflowSet),
            );
    }
}

fn select_provider(
    mut requests: PopulatedMessageReader<ProviderSelectRequest>,
    mut sessions: Query<(&Session, &mut VaultWorkflow)>,
    mut connect_github: MessageWriter<ConnectGithubRequest>,
    mut connect_cloud: MessageWriter<ConnectCloudRequest>,
) {
    for request in requests.read() {
        let target = request.target;
        let provider = request.provider;
        let Ok((subscriber, mut workflow)) = sessions.get_mut(target) else {
            continue;
        };
        workflow.state.provider = Some(provider);
        workflow.state.destination = Destination::Create;
        workflow.state.selected_repository.clear();
        if provider == ConnectionProvider::Github {
            if subscriber.state.vault.github_owner.is_empty() {
                connect_github.write(ConnectGithubRequest { target });
            }
            continue;
        }
        workflow.state.repository_name = "vmux-vault".to_string();
        connect_cloud.write(ConnectCloudRequest {
            target,
            provider: <&str>::from(provider).to_string(),
        });
    }
}

fn select_destination(
    mut requests: PopulatedMessageReader<DestinationSelectRequest>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    for request in requests.read() {
        let Ok(mut workflow) = workflows.get_mut(request.target) else {
            continue;
        };
        workflow.state.destination = request.destination;
    }
}

fn select_owner(
    mut requests: PopulatedMessageReader<OwnerSelectRequest>,
    mut sessions: Query<(&Session, &mut VaultWorkflow)>,
) {
    for request in requests.read() {
        let Ok((subscriber, mut workflow)) = sessions.get_mut(request.target) else {
            continue;
        };
        let owner = &request.owner;
        if !subscriber.state.vault.github_owners.contains(owner) {
            continue;
        }
        workflow.state.selected_owner.clone_from(owner);
        workflow.state.repository_name = SuggestedRepositoryName::from((
            owner.as_str(),
            subscriber.state.vault.repositories.as_slice(),
        ))
        .0;
        workflow.state.selected_repository.clear();
    }
}

fn set_repository_name(
    mut requests: PopulatedMessageReader<RepositoryNameRequest>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    for request in requests.read() {
        let Ok(mut workflow) = workflows.get_mut(request.target) else {
            continue;
        };
        workflow.state.repository_name.clone_from(&request.name);
    }
}

fn select_repository(
    mut requests: PopulatedMessageReader<RepositorySelectRequest>,
    mut workflows: Query<&mut VaultWorkflow>,
    mut recents: MessageWriter<RecordRecent<String, RecentTarget>>,
) {
    for request in requests.read() {
        let Ok(mut workflow) = workflows.get_mut(request.target) else {
            continue;
        };
        let repository = &request.repository;
        workflow.state.selected_repository.clone_from(repository);
        if !repository.trim().is_empty() {
            let provider = workflow
                .state
                .provider
                .map_or("vault", <&str>::from)
                .to_string();
            recents.write(RecordRecent {
                key: repository.clone(),
                value: RecentTarget {
                    provider,
                    target: repository.clone(),
                },
            });
        }
    }
}

fn set_privacy(
    mut requests: PopulatedMessageReader<PrivacyRequest>,
    mut workflows: Query<&mut VaultWorkflow>,
) {
    for request in requests.read() {
        let Ok(mut workflow) = workflows.get_mut(request.target) else {
            continue;
        };
        workflow.state.private = request.private;
    }
}
