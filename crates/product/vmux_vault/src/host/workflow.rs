use std::collections::BTreeSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiPageReady, UiStateWrite};

use crate::state::{
    VaultConnectionProvider, VaultDestinationSelectRequest, VaultNotice, VaultOperation,
    VaultOperationKind, VaultOperationState, VaultOwnerChoice, VaultOwnerKind,
    VaultOwnerSelectRequest, VaultPrivacyRequest, VaultProviderSelectRequest,
    VaultRecoveryConfirmationRequest, VaultRecoveryInputRequest, VaultRefreshRequest,
    VaultRepository, VaultRepositoryChoice, VaultRepositoryNameRequest,
    VaultRepositorySelectRequest, VaultSyncStatus, VaultUiState, VaultWorkflowConnectRequest,
    VaultWorkflowCreateRequest, VaultWorkflowState,
};

use super::{
    OperationSet, VaultPlugin, VaultRegistry, VaultSubscriber, VaultWorkflow, WorkflowPlugin,
};

mod actions;
pub(super) mod selection;

impl Plugin for WorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiIpcEventPlugin::<(
                VaultProviderSelectRequest,
                VaultDestinationSelectRequest,
                VaultOwnerSelectRequest,
                VaultRepositoryNameRequest,
                VaultRepositorySelectRequest,
                VaultPrivacyRequest,
                VaultWorkflowCreateRequest,
                VaultWorkflowConnectRequest,
                VaultRecoveryConfirmationRequest,
                VaultRecoveryInputRequest,
                VaultRefreshRequest,
            )>::default(),
            selection::SelectionPlugin,
            actions::ActionsPlugin,
        ))
        .add_observer(page_ready)
        .add_observer(refresh)
        .add_systems(
            Update,
            emit_state
                .after(OperationSet)
                .run_if(any_with_component::<VaultSubscriber>),
        );
    }
}

impl From<&str> for VaultWorkflow {
    fn from(url: &str) -> Self {
        let provider = url
            .split_once("?provider=")
            .and_then(|(_, query)| query.split(['&', '#']).next())
            .and_then(|provider| match provider {
                "github" => Some(VaultConnectionProvider::Github),
                "google_drive" | "cloud_folder" => Some(VaultConnectionProvider::GoogleDrive),
                "dropbox" => Some(VaultConnectionProvider::Dropbox),
                "onedrive" => Some(VaultConnectionProvider::OneDrive),
                _ => None,
            });
        Self {
            state: VaultWorkflowState {
                provider,
                ..Default::default()
            },
        }
    }
}

impl From<(&VaultWorkflowState, &VaultUiState, bool)> for VaultWorkflowState {
    fn from(
        (current, state, snapshot_changed): (&VaultWorkflowState, &VaultUiState, bool),
    ) -> Self {
        let vault = &state.vault;
        let mut p = current.clone();
        if !vault.github_owner.is_empty()
            && (p.selected_owner.is_empty() || !vault.github_owners.contains(&p.selected_owner))
        {
            p.selected_owner.clone_from(&vault.github_owner);
        }
        if snapshot_changed && vault.repositories_loaded && p.repository_name == "vmux-vault" {
            p.repository_name = VaultRepositoryNameRequest::from((
                p.selected_owner.as_str(),
                vault.repositories.as_slice(),
            ))
            .name;
        }
        if vault.unlocked {
            p.recovery_input.clear();
        }
        if state.generated_recovery_key.is_empty() {
            p.recovery_confirmation.clear();
        }
        let confirmation = String::try_from(WorkflowHelpers(&p.recovery_confirmation)).ok();
        p.recovery_confirmation_complete = confirmation.is_some();
        p.recovery_confirmation_matches = confirmation.is_some()
            && confirmation
                == String::try_from(WorkflowHelpers(&state.generated_recovery_key)).ok();
        p.recovery_input_complete = String::try_from(WorkflowHelpers(&p.recovery_input)).is_ok();
        p.owners = vault
            .github_owners
            .iter()
            .map(|owner| VaultOwnerChoice {
                value: owner.clone(),
                kind: if owner == &vault.github_owner {
                    VaultOwnerKind::User
                } else {
                    VaultOwnerKind::Organization
                },
            })
            .collect();
        let owner_prefix = format!("{}/", p.selected_owner);
        p.repositories = vault
            .repositories
            .iter()
            .filter(|repo| repo.name.starts_with(&owner_prefix))
            .map(|repo| VaultRepositoryChoice {
                value: repo.url.clone(),
                name: repo.name.clone(),
                empty: repo.empty,
            })
            .collect();
        if !p
            .repositories
            .iter()
            .any(|repo| repo.value == p.selected_repository)
        {
            p.selected_repository.clear();
        }
        let op = state.operation.as_ref();
        p.connected = vault.initialized && !vault.remote.is_empty();
        p.pending = op
            .filter(|op| !matches!(op.state, VaultOperationState::Completed(_)))
            .map(|op| op.kind);
        let gh_ready = !vault.github_owner.is_empty() && vault.repositories_loaded;
        p.authenticated = p.provider.is_some_and(|provider| {
            if provider == VaultConnectionProvider::Github {
                gh_ready
            } else {
                !state.cloud_root.is_empty()
            }
        });
        p.connecting = p.pending.is_some_and(|kind| {
            matches!(
                kind,
                VaultOperationKind::ConnectGithub | VaultOperationKind::ConnectCloud
            )
        }) || p.provider.is_some_and(|provider| {
            provider == VaultConnectionProvider::Github
                && !vault.github_owner.is_empty()
                && !vault.repositories_loaded
        });
        let pending_changes = vault
            .dirty
            .saturating_add(vault.ahead)
            .saturating_add(vault.behind);
        p.sync_status = if vault.sync_failed {
            VaultSyncStatus::Failed
        } else if pending_changes > 0 {
            VaultSyncStatus::Changes(pending_changes)
        } else {
            VaultSyncStatus::Clean
        };
        p.notice = op.and_then(|op| Option::<VaultNotice>::from(WorkflowNotice(op)));
        p.github_device_code = op
            .and_then(|op| match &op.state {
                VaultOperationState::Authorizing(auth) => Some(auth.code.clone()),
                _ => None,
            })
            .unwrap_or_default();
        p
    }
}

struct WorkflowNotice<'a>(&'a VaultOperation);

impl From<WorkflowNotice<'_>> for Option<VaultNotice> {
    fn from(notice: WorkflowNotice<'_>) -> Self {
        let operation = notice.0;
        let VaultOperationState::Completed(completion) = &operation.state else {
            return None;
        };
        if completion.success
            && matches!(
                operation.kind,
                VaultOperationKind::GenerateRecoveryKey
                    | VaultOperationKind::CreateRecoveryKey
                    | VaultOperationKind::ConnectCloud
                    | VaultOperationKind::ConnectGithub
            )
        {
            return None;
        }
        let message_id =
            if completion.success {
                match operation.kind {
                    VaultOperationKind::Create => "vault-result-created",
                    VaultOperationKind::Connect => "vault-result-connected",
                    VaultOperationKind::Sync => "vault-result-synced",
                    VaultOperationKind::ConnectGithub => "vault-result-github-connected",
                    VaultOperationKind::ConnectFolder => "vault-result-folder-connected",
                    VaultOperationKind::GenerateRecoveryKey
                    | VaultOperationKind::CreateRecoveryKey => "vault-result-created",
                    VaultOperationKind::UnlockRecoveryKey => "vault-result-connected",
                    VaultOperationKind::ConnectCloud => "vault-result-connected",
                    VaultOperationKind::CreateCloudFolder
                    | VaultOperationKind::ChooseCloudFolder => "vault-result-folder-connected",
                }
            } else {
                match operation.kind {
                    VaultOperationKind::Sync => "vault-backup-failed",
                    VaultOperationKind::GenerateRecoveryKey
                    | VaultOperationKind::CreateRecoveryKey => "vault-recovery-key-create-failed",
                    VaultOperationKind::UnlockRecoveryKey => "vault-recovery-key-invalid",
                    _ => "",
                }
            };
        if !completion.success && message_id.is_empty() && completion.message.is_empty() {
            return None;
        }
        Some(VaultNotice {
            success: completion.success,
            message: completion.message.clone(),
            message_id: message_id.to_string(),
        })
    }
}

pub(super) struct WorkflowHelpers<'a>(pub(super) &'a str);

impl From<(&str, &[VaultRepository])> for VaultRepositoryNameRequest {
    fn from((owner, repositories): (&str, &[VaultRepository])) -> Self {
        let prefix = format!("{owner}/");
        let names = repositories
            .iter()
            .filter_map(|repository| repository.name.strip_prefix(&prefix))
            .collect::<BTreeSet<_>>();
        if !names.contains("vmux-vault") {
            return Self {
                name: "vmux-vault".to_string(),
            };
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("vmux-vault-{suffix}");
            if !names.contains(candidate.as_str()) {
                return Self { name: candidate };
            }
            suffix += 1;
        }
    }
}

impl TryFrom<WorkflowHelpers<'_>> for String {
    type Error = ();

    fn try_from(helpers: WorkflowHelpers<'_>) -> Result<Self, ()> {
        let normalized = helpers
            .0
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|character| !character.is_ascii_whitespace() && *character != '-')
            .collect::<Self>();
        let encoded = normalized.strip_prefix("vmux").unwrap_or(&normalized);
        if encoded.len() == 64 && encoded.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            Ok(encoded.to_string())
        } else {
            Err(())
        }
    }
}

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut registry: Query<&mut VaultRegistry>,
    mut subscribers: Query<&mut VaultWorkflow, With<VaultSubscriber>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(page) = pages.get(webview) else {
        return;
    };
    if !page.url.starts_with(VaultPlugin::url()) {
        return;
    }
    let requested = VaultWorkflow::from(page.url.as_str());
    if let Ok(mut workflow) = subscribers.get_mut(webview) {
        if workflow.state.provider.is_none() {
            workflow.state.provider = requested.state.provider;
        }
    } else {
        commands
            .entity(webview)
            .insert((VaultSubscriber::default(), requested));
    }
    let Ok(mut state) = registry.single_mut() else {
        return;
    };
    state.dirty = true;
    state.loaded = false;
    state.generation = state.generation.wrapping_add(1);
    state.revision = state.revision.wrapping_add(1);
}

fn refresh(
    trigger: On<UiEvent<VaultRefreshRequest>>,
    mut registry: Query<&mut VaultRegistry>,
    pages: Query<&vmux_ecs::PageMetadata>,
    mut subscribers: Query<&mut VaultWorkflow, With<VaultSubscriber>>,
    mut commands: Commands,
) {
    let Ok(mut state) = registry.single_mut() else {
        return;
    };
    let webview = trigger.event_target();
    let requested = pages
        .get(webview)
        .map(|page| VaultWorkflow::from(page.url.as_str()))
        .unwrap_or_default();
    if let Ok(mut workflow) = subscribers.get_mut(webview) {
        if workflow.state.provider.is_none() {
            workflow.state.provider = requested.state.provider;
        }
    } else {
        commands
            .entity(webview)
            .insert((VaultSubscriber::default(), requested));
    }
    state.dirty = true;
    state.loaded = false;
    state.load_repositories |= trigger.event().payload.load_repositories;
    state.generation = state.generation.wrapping_add(1);
    state.revision = state.revision.wrapping_add(1);
}

fn emit_state(
    registry: Query<&VaultRegistry>,
    mut subscribers: Query<(Entity, &mut VaultSubscriber, &mut VaultWorkflow)>,
    mut commands: Commands,
) {
    let Ok(state) = registry.single() else {
        return;
    };
    for (entity, mut subscriber, mut workflow) in &mut subscribers {
        let snapshot_changed = if subscriber.snapshot_revision == state.revision {
            false
        } else {
            subscriber.snapshot_revision = state.revision;
            subscriber.state.vault = state.snapshot.clone();
            subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
            true
        };
        let projected =
            VaultWorkflowState::from((&workflow.state, &subscriber.state, snapshot_changed));
        if workflow.state != projected {
            workflow.state = projected;
        }
        if subscriber.state.workflow != workflow.state {
            subscriber.state.workflow.clone_from(&workflow.state);
            subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
        }
        if subscriber.emitted_revision == subscriber.revision {
            continue;
        }
        commands.trigger(UiStateWrite::<VaultUiState>::from_event(
            entity,
            &subscriber.state,
        ));
        subscriber.emitted_revision = subscriber.revision;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{VaultCompletion, VaultSnapshot};

    #[test]
    fn page_ready_registers_state_subscriber() {
        let mut app = App::new();
        app.add_observer(page_ready);
        app.world_mut().spawn(VaultRegistry::default());
        let webview = app
            .world_mut()
            .spawn(vmux_ecs::PageMetadata {
                url: "vmux://vault/?provider=dropbox".to_string(),
                ..Default::default()
            })
            .id();

        app.world_mut().trigger(UiPageReady { page: webview });
        app.update();

        assert!(app.world().get::<VaultSubscriber>(webview).is_some());
        assert_eq!(
            app.world()
                .get::<VaultWorkflow>(webview)
                .unwrap()
                .state
                .provider,
            Some(VaultConnectionProvider::Dropbox)
        );
    }

    #[test]
    fn projects_choices_notice_and_recovery_validation() {
        let recovery_key = format!("vmux-{}", "a".repeat(64));
        let state = VaultUiState {
            vault: VaultSnapshot {
                github_owner: "jun".to_string(),
                github_owners: vec!["jun".to_string(), "vmux-ai".to_string()],
                repositories: vec![
                    VaultRepository {
                        name: "jun/vmux-vault".to_string(),
                        url: "first".to_string(),
                        private: true,
                        empty: false,
                    },
                    VaultRepository {
                        name: "jun/vmux-vault-2".to_string(),
                        url: "second".to_string(),
                        private: true,
                        empty: true,
                    },
                    VaultRepository {
                        name: "vmux-ai/shared".to_string(),
                        url: "other".to_string(),
                        private: false,
                        empty: false,
                    },
                ],
                repositories_loaded: true,
                dirty: 2,
                ..Default::default()
            },
            operation: Some(VaultOperation {
                operation_id: 8,
                kind: VaultOperationKind::Sync,
                state: VaultOperationState::Completed(VaultCompletion {
                    success: false,
                    message: "network".to_string(),
                    pending_upload: false,
                }),
            }),
            generated_recovery_key: recovery_key.clone(),
            workflow: VaultWorkflowState {
                recovery_confirmation: recovery_key,
                ..Default::default()
            },
            ..Default::default()
        };
        let workflow = VaultWorkflowState::from((&state.workflow, &state, true));

        assert_eq!(workflow.selected_owner, "jun");
        assert_eq!(workflow.repository_name, "vmux-vault-3");
        assert_eq!(workflow.repositories.len(), 2);
        assert_eq!(workflow.owners[0].kind, VaultOwnerKind::User);
        assert_eq!(workflow.owners[1].kind, VaultOwnerKind::Organization);
        assert_eq!(workflow.sync_status, VaultSyncStatus::Changes(2));
        assert!(workflow.recovery_confirmation_complete);
        assert!(workflow.recovery_confirmation_matches);
        assert_eq!(
            workflow
                .notice
                .as_ref()
                .map(|notice| notice.message_id.as_str()),
            Some("vault-backup-failed")
        );
    }

    #[test]
    fn reads_the_requested_provider_from_the_page_url() {
        assert_eq!(
            VaultWorkflow::from("vmux://vault/?provider=dropbox")
                .state
                .provider,
            Some(VaultConnectionProvider::Dropbox)
        );
        assert_eq!(
            VaultWorkflow::from("vmux://vault/?provider=cloud_folder")
                .state
                .provider,
            Some(VaultConnectionProvider::GoogleDrive)
        );
    }
}
