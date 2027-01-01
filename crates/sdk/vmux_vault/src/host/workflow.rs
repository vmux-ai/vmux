use std::collections::BTreeSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;

use crate::state::{
    ConnectionProvider, Notice, Operation, OperationKind, OperationState, OwnerChoice, OwnerKind,
    Repository, RepositoryChoice, SessionState, SyncStatus, WorkflowState,
};

use super::commands;
use super::requests::{
    CommandInvocation, DestinationSelectRequest, OwnerSelectRequest, PrivacyRequest,
    ProviderSelectRequest, RecoveryConfirmationRequest, RecoveryInputRequest, RefreshRequest,
    RepositoryNameRequest, RepositorySelectRequest, WorkflowConnectRequest, WorkflowCreateRequest,
};
use super::{
    CommandSet, OperationSet, Registry, Session, VaultWorkflow, WorkflowPlugin, WorkflowSet,
};

mod actions;
pub(super) mod selection;

impl Plugin for WorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CommandInvocation>()
            .add_message::<RefreshRequest>()
            .add_message::<ProviderSelectRequest>()
            .add_message::<DestinationSelectRequest>()
            .add_message::<OwnerSelectRequest>()
            .add_message::<RepositoryNameRequest>()
            .add_message::<RepositorySelectRequest>()
            .add_message::<PrivacyRequest>()
            .add_message::<WorkflowCreateRequest>()
            .add_message::<WorkflowConnectRequest>()
            .add_message::<RecoveryConfirmationRequest>()
            .add_message::<RecoveryInputRequest>()
            .add_plugins((selection::SelectionPlugin, actions::ActionsPlugin))
            .configure_sets(
                Update,
                (CommandSet, WorkflowSet).chain().before(OperationSet),
            )
            .add_systems(Update, commands::dispatch.in_set(CommandSet))
            .add_systems(
                Update,
                (sync_added_sessions, sync_changed_pages, refresh)
                    .chain()
                    .in_set(WorkflowSet),
            )
            .add_systems(
                Update,
                emit_state
                    .after(OperationSet)
                    .run_if(any_with_component::<Session>),
            );
    }
}

impl From<&str> for VaultWorkflow {
    fn from(url: &str) -> Self {
        let provider = url
            .split_once("?provider=")
            .and_then(|(_, query)| query.split(['&', '#']).next())
            .and_then(|provider| match provider {
                "github" => Some(ConnectionProvider::Github),
                "google_drive" | "cloud_folder" => Some(ConnectionProvider::GoogleDrive),
                "dropbox" => Some(ConnectionProvider::Dropbox),
                "onedrive" => Some(ConnectionProvider::OneDrive),
                _ => None,
            });
        Self {
            state: WorkflowState {
                provider,
                ..Default::default()
            },
        }
    }
}

pub(super) struct SuggestedRepositoryName(pub(super) String);

impl From<(&str, &[Repository])> for SuggestedRepositoryName {
    fn from((owner, repositories): (&str, &[Repository])) -> Self {
        let prefix = format!("{owner}/");
        let names = repositories
            .iter()
            .filter_map(|repository| repository.name.strip_prefix(&prefix))
            .collect::<BTreeSet<_>>();
        if !names.contains("vmux-vault") {
            return Self("vmux-vault".to_string());
        }
        let mut suffix = 2usize;
        loop {
            let candidate = format!("vmux-vault-{suffix}");
            if !names.contains(candidate.as_str()) {
                return Self(candidate);
            }
            suffix += 1;
        }
    }
}

impl From<(&WorkflowState, &SessionState, bool)> for WorkflowState {
    fn from((current, state, snapshot_changed): (&WorkflowState, &SessionState, bool)) -> Self {
        let vault = &state.vault;
        let mut p = current.clone();
        if !vault.github_owner.is_empty()
            && (p.selected_owner.is_empty() || !vault.github_owners.contains(&p.selected_owner))
        {
            p.selected_owner.clone_from(&vault.github_owner);
        }
        if snapshot_changed && vault.repositories_loaded && p.repository_name == "vmux-vault" {
            p.repository_name = SuggestedRepositoryName::from((
                p.selected_owner.as_str(),
                vault.repositories.as_slice(),
            ))
            .0;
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
            .map(|owner| OwnerChoice {
                value: owner.clone(),
                kind: if owner == &vault.github_owner {
                    OwnerKind::User
                } else {
                    OwnerKind::Organization
                },
            })
            .collect();
        let owner_prefix = format!("{}/", p.selected_owner);
        p.repositories = vault
            .repositories
            .iter()
            .filter(|repo| repo.name.starts_with(&owner_prefix))
            .map(|repo| RepositoryChoice {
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
            .filter(|op| !matches!(op.state, OperationState::Completed(_)))
            .map(|op| op.kind);
        let gh_ready = !vault.github_owner.is_empty() && vault.repositories_loaded;
        p.authenticated = p.provider.is_some_and(|provider| {
            if provider == ConnectionProvider::Github {
                gh_ready
            } else {
                !state.cloud_root.is_empty()
            }
        });
        p.connecting = p.pending.is_some_and(|kind| {
            matches!(
                kind,
                OperationKind::ConnectGithub | OperationKind::ConnectCloud
            )
        }) || p.provider.is_some_and(|provider| {
            provider == ConnectionProvider::Github
                && !vault.github_owner.is_empty()
                && !vault.repositories_loaded
        });
        let pending_changes = vault
            .dirty
            .saturating_add(vault.ahead)
            .saturating_add(vault.behind);
        p.sync_status = if vault.sync_failed {
            SyncStatus::Failed
        } else if pending_changes > 0 {
            SyncStatus::Changes(pending_changes)
        } else {
            SyncStatus::Clean
        };
        p.notice = op.and_then(|op| Option::<Notice>::from(WorkflowNotice(op)));
        p.github_device_code = op
            .and_then(|op| match &op.state {
                OperationState::Authorizing(auth) => Some(auth.code.clone()),
                _ => None,
            })
            .unwrap_or_default();
        p
    }
}

struct WorkflowNotice<'a>(&'a Operation);

impl From<WorkflowNotice<'_>> for Option<Notice> {
    fn from(notice: WorkflowNotice<'_>) -> Self {
        let operation = notice.0;
        let OperationState::Completed(completion) = &operation.state else {
            return None;
        };
        if completion.success
            && matches!(
                operation.kind,
                OperationKind::GenerateRecoveryKey
                    | OperationKind::CreateRecoveryKey
                    | OperationKind::ConnectCloud
                    | OperationKind::ConnectGithub
            )
        {
            return None;
        }
        let message_id = if completion.success {
            match operation.kind {
                OperationKind::Create => "vault-result-created",
                OperationKind::Connect => "vault-result-connected",
                OperationKind::Sync => "vault-result-synced",
                OperationKind::ConnectGithub => "vault-result-github-connected",
                OperationKind::ConnectFolder => "vault-result-folder-connected",
                OperationKind::GenerateRecoveryKey | OperationKind::CreateRecoveryKey => {
                    "vault-result-created"
                }
                OperationKind::UnlockRecoveryKey => "vault-result-connected",
                OperationKind::ConnectCloud => "vault-result-connected",
                OperationKind::CreateCloudFolder | OperationKind::ChooseCloudFolder => {
                    "vault-result-folder-connected"
                }
            }
        } else {
            match operation.kind {
                OperationKind::Sync => "vault-backup-failed",
                OperationKind::GenerateRecoveryKey | OperationKind::CreateRecoveryKey => {
                    "vault-recovery-key-create-failed"
                }
                OperationKind::UnlockRecoveryKey => "vault-recovery-key-invalid",
                _ => "",
            }
        };
        if !completion.success && message_id.is_empty() && completion.message.is_empty() {
            return None;
        }
        Some(Notice {
            success: completion.success,
            message: completion.message.clone(),
            message_id: message_id.to_string(),
        })
    }
}

pub(super) struct WorkflowHelpers<'a>(pub(super) &'a str);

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

fn sync_added_sessions(
    mut sessions: Populated<(&mut VaultWorkflow, Option<&PageMetadata>), Added<Session>>,
    mut registry: Query<&mut Registry>,
) {
    for (mut workflow, page) in &mut sessions {
        if let Some(page) = page
            && workflow.state.provider.is_none()
        {
            workflow.state.provider = VaultWorkflow::from(page.url.as_str()).state.provider;
        }
    }
    let Ok(mut state) = registry.single_mut() else {
        return;
    };
    state.dirty = true;
    state.loaded = false;
    state.generation = state.generation.wrapping_add(1);
    state.revision = state.revision.wrapping_add(1);
}

fn sync_changed_pages(
    mut sessions: Populated<
        (&mut VaultWorkflow, &PageMetadata),
        (With<Session>, Changed<PageMetadata>),
    >,
) {
    for (mut workflow, page) in &mut sessions {
        if workflow.state.provider.is_none() {
            workflow.state.provider = VaultWorkflow::from(page.url.as_str()).state.provider;
        }
    }
}

fn refresh(
    mut requests: PopulatedMessageReader<RefreshRequest>,
    mut registry: Query<&mut Registry>,
    pages: Query<&PageMetadata>,
    mut sessions: Query<&mut VaultWorkflow, With<Session>>,
    mut commands: Commands,
) {
    let Ok(mut state) = registry.single_mut() else {
        return;
    };
    for request in requests.read() {
        let webview = request.target;
        let requested = pages
            .get(webview)
            .map(|page| VaultWorkflow::from(page.url.as_str()))
            .unwrap_or_default();
        if let Ok(mut workflow) = sessions.get_mut(webview) {
            if workflow.state.provider.is_none() {
                workflow.state.provider = requested.state.provider;
            }
        } else {
            commands
                .entity(webview)
                .insert((Session::default(), requested));
        }
        state.dirty = true;
        state.loaded = false;
        state.load_repositories |= request.load_repositories;
        state.generation = state.generation.wrapping_add(1);
        state.revision = state.revision.wrapping_add(1);
    }
}

fn emit_state(
    registry: Query<&Registry>,
    mut sessions: Query<(&mut Session, &mut VaultWorkflow, &mut SessionState)>,
) {
    let Ok(state) = registry.single() else {
        return;
    };
    for (mut subscriber, mut workflow, mut projected_state) in &mut sessions {
        let snapshot_changed = if subscriber.snapshot_revision == state.revision {
            false
        } else {
            subscriber.snapshot_revision = state.revision;
            subscriber.state.vault = state.snapshot.clone();
            subscriber.revision = subscriber.revision.wrapping_add(1).max(1);
            true
        };
        let projected = WorkflowState::from((&workflow.state, &subscriber.state, snapshot_changed));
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
        if *projected_state != subscriber.state {
            projected_state.clone_from(&subscriber.state);
        }
        subscriber.emitted_revision = subscriber.revision;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Completion, Snapshot};

    #[test]
    fn adding_session_parses_provider_and_marks_registry_dirty() {
        let mut app = App::new();
        app.add_systems(Update, sync_added_sessions);
        let registry = app
            .world_mut()
            .spawn(Registry {
                dirty: false,
                loaded: true,
                ..Default::default()
            })
            .id();
        let webview = app
            .world_mut()
            .spawn((
                Session::default(),
                PageMetadata {
                    url: "app://vault/?provider=dropbox".to_string(),
                    ..Default::default()
                },
            ))
            .id();

        app.update();

        assert!(app.world().get::<Registry>(registry).unwrap().dirty);
        assert_eq!(
            app.world()
                .get::<VaultWorkflow>(webview)
                .unwrap()
                .state
                .provider,
            Some(ConnectionProvider::Dropbox)
        );
    }

    #[test]
    fn projects_choices_notice_and_recovery_validation() {
        let recovery_key = format!("vmux-{}", "a".repeat(64));
        let state = SessionState {
            vault: Snapshot {
                github_owner: "jun".to_string(),
                github_owners: vec!["jun".to_string(), "vmux-ai".to_string()],
                repositories: vec![
                    Repository {
                        name: "jun/vmux-vault".to_string(),
                        url: "first".to_string(),
                        private: true,
                        empty: false,
                    },
                    Repository {
                        name: "jun/vmux-vault-2".to_string(),
                        url: "second".to_string(),
                        private: true,
                        empty: true,
                    },
                    Repository {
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
            operation: Some(Operation {
                operation_id: 8,
                kind: OperationKind::Sync,
                state: OperationState::Completed(Completion {
                    success: false,
                    message: "network".to_string(),
                    pending_upload: false,
                }),
            }),
            generated_recovery_key: recovery_key.clone(),
            workflow: WorkflowState {
                recovery_confirmation: recovery_key,
                ..Default::default()
            },
            ..Default::default()
        };
        let workflow = WorkflowState::from((&state.workflow, &state, true));

        assert_eq!(workflow.selected_owner, "jun");
        assert_eq!(workflow.repository_name, "vmux-vault-3");
        assert_eq!(workflow.repositories.len(), 2);
        assert_eq!(workflow.owners[0].kind, OwnerKind::User);
        assert_eq!(workflow.owners[1].kind, OwnerKind::Organization);
        assert_eq!(workflow.sync_status, SyncStatus::Changes(2));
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
            VaultWorkflow::from("app://vault/?provider=dropbox")
                .state
                .provider,
            Some(ConnectionProvider::Dropbox)
        );
        assert_eq!(
            VaultWorkflow::from("app://vault/?provider=cloud_folder")
                .state
                .provider,
            Some(ConnectionProvider::GoogleDrive)
        );
    }
}
