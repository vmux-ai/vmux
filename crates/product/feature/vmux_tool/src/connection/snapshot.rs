use std::path::PathBuf;

use super::{
    McpCompletion, McpObservationVersion, McpPageState, McpSnapshotRequest, PendingMcpSnapshot,
    auth,
};
use crate::ToolStore;
use crate::mcp_config::McpResolvedServer;
use bevy::ecs::change_detection::Tick;
use bevy::prelude::*;
use bevy::tasks::Task;
use vmux_ecs::profile::McpCredentials;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_profile::mcp_credentials::{
    McpCredentialStorage, McpCredentialTransaction, McpOauthCredentials,
};
use zeroize::Zeroize;

mod apply;
mod collect;
#[cfg(test)]
mod tests;

pub(super) struct SnapshotPlugin;

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((collect::CollectPlugin, apply::ApplyPlugin))
            .configure_sets(
                Update,
                (Stage::Prepare, Stage::Collect, Stage::Apply)
                    .chain()
                    .in_set(SnapshotSet)
                    .after(auth::AuthSet)
                    .after(super::remove::RemoveSet),
            )
            .add_systems(
                Update,
                (refresh_on_mcp_change, invalidate, start, cancel)
                    .chain()
                    .in_set(Stage::Prepare),
            );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    Prepare,
    Collect,
    Apply,
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SnapshotSet;

#[derive(Component)]
pub(super) struct SnapshotContext {
    pub(super) generation: u64,
    pub(super) sequence: u64,
    pub(super) owner: Entity,
    source_tick: Tick,
    pub(super) result: Option<McpCompletion>,
}

#[derive(Component)]
struct SnapshotPaths {
    config_dir: PathBuf,
    profile_dir: PathBuf,
}

#[derive(Component)]
struct SnapshotMcp(Result<Vec<McpResolvedServer>, String>);

#[derive(Component)]
struct Reading;

#[derive(Component)]
struct Ready;

#[derive(Component)]
struct Refused(String);

#[derive(Component)]
struct CredentialLease {
    _lease: McpCredentialTransaction,
}

#[derive(Component)]
struct CredentialLeaseTask(Task<Result<CredentialLease, String>>);

#[derive(Component)]
struct CredentialReadRequest {
    id: String,
    source_tick: Tick,
    storage: McpCredentialStorage,
}

struct CredentialReadRequestOps<'a>(&'a CredentialReadRequest);

impl CredentialReadRequestOps<'_> {
    fn load(&self) -> Result<Option<SecretHandle>, String> {
        self.0
            .storage
            .load(&self.0.id)
            .map(|value| value.map(SecretHandle))
    }
}

struct SecretHandle(McpOauthCredentials);

impl Drop for SecretHandle {
    fn drop(&mut self) {
        self.0.client_secret.zeroize();
        self.0.access_token.zeroize();
        self.0.refresh_token.zeroize();
        self.0.client_id.zeroize();
        self.0.token_endpoint.zeroize();
        self.0.scope.zeroize();
        self.0.resource.zeroize();
    }
}

#[derive(Component)]
struct CredentialReadTask(Task<Result<Option<SecretHandle>, String>>);

#[derive(Component)]
struct CredentialReadResult(Result<Option<SecretHandle>, String>);

#[derive(Component)]
struct SnapshotServerFacts {
    source_tick: Tick,
}

fn refresh_on_mcp_change(
    mut changes: MessageReader<crate::ToolInventoryChanged>,
    pages: Query<(Entity, &McpPageState)>,
    mut commands: Commands,
) {
    if changes.read().any(|change| change.0.is("mcp")) {
        for (target, state) in &pages {
            if state.loaded && !state.loading && !state.pending {
                commands.trigger(McpSnapshotRequest { target });
            }
        }
    }
}

fn invalidate(
    mut credentials: Query<(
        Entity,
        Ref<McpCredentials>,
        Option<&mut McpObservationVersion>,
    )>,
    mut states: Query<&mut McpPageState>,
) {
    let valid_owner = match credentials.single_mut() {
        Ok((owner, source, Some(mut version))) => {
            if version.valid && version.source_tick != Some(source.last_changed()) {
                version.valid = false;
            }
            version.valid.then_some(owner)
        }
        Ok((_, _, None)) => None,
        Err(_) => {
            for (_, _, version) in &mut credentials {
                if let Some(mut version) = version {
                    version.valid = false;
                }
            }
            None
        }
    };
    for mut state in &mut states {
        if state.loaded && state.owner != valid_owner {
            state.loaded = false;
        }
    }
}

#[allow(clippy::type_complexity)]
fn start(
    requests: Query<(Entity, &PendingMcpSnapshot)>,
    mut credentials: Query<(
        Entity,
        Ref<McpCredentials>,
        Option<&vmux_ecs::profile::ProfileDirectories>,
        Option<&mut McpObservationVersion>,
    )>,
    mut states: Query<&mut McpPageState>,
    mut commands: Commands,
) {
    let Ok((owner, credentials, directories, mut version)) = credentials.single_mut() else {
        for (_, _, _, version) in &mut credentials {
            if let Some(mut version) = version {
                version.valid = false;
                version.source_tick = None;
            }
        }
        for (target, request) in &requests {
            if let Ok(mut state) = states.get_mut(target) {
                state.loading = false;
                state.pending = false;
                state.loaded = false;
                state.owner = None;
            }
            commands
                .entity(target)
                .remove::<PendingMcpSnapshot>()
                .insert(request.result.clone().unwrap_or(McpCompletion {
                    id: String::new(),
                    disconnect: false,
                    success: false,
                    message: "MCP source Profile is unavailable".into(),
                }));
        }
        return;
    };
    let mut next_sequence = version.as_deref().map_or(0, |v| v.next);
    let mut spawned_any = false;
    for (target, request) in &requests {
        commands.entity(target).remove::<PendingMcpSnapshot>();
        let Ok(mut state) = states.get_mut(target) else {
            continue;
        };
        if state.generation != request.generation {
            continue;
        }
        state.owner = Some(owner);
        next_sequence = next_sequence.wrapping_add(1).max(1);
        spawned_any = true;
        let (store, config_dir, profile_dir) = match directories {
            Some(paths) => (
                ToolStore::new(paths.0.config(), paths.0.home()),
                paths.0.config(),
                paths.0.profile(),
            ),
            None => {
                let paths = vmux_profile::ProfilePaths::current();
                (ToolStore::current(), paths.config(), paths.profile())
            }
        };
        commands.spawn((
            Operation::bundle("mcp.snapshot").unwrap().running(),
            OperationTarget::new(target),
            OperationRetained,
            SnapshotContext {
                generation: request.generation,
                sequence: next_sequence,
                owner,
                source_tick: credentials.last_changed(),
                result: request.result.clone(),
            },
            auth::Credentials((*credentials).clone()),
            store,
            SnapshotPaths {
                config_dir,
                profile_dir,
            },
        ));
    }
    if spawned_any {
        if let Some(ref mut version) = version {
            version.next = next_sequence;
        } else {
            commands.entity(owner).insert(McpObservationVersion {
                next: next_sequence,
                ..Default::default()
            });
        }
    }
}

fn cancel(
    snapshots: Query<
        (
            Entity,
            &SnapshotContext,
            Option<&OperationTarget>,
            &OperationState,
        ),
        Without<Refused>,
    >,
    states: Query<&McpPageState>,
    credentials: Query<(Entity, Ref<McpCredentials>, Option<&McpObservationVersion>)>,
    mut commands: Commands,
) {
    for (entity, snapshot, target, state) in &snapshots {
        let single = credentials.single().ok();
        let current = single.as_ref().is_some_and(|(owner, source, _)| {
            *owner == snapshot.owner && source.last_changed() == snapshot.source_tick
        });
        let current_seq = single
            .as_ref()
            .and_then(|(_, _, version)| version.as_ref())
            .map_or(0, |version| version.current);
        let page = target.and_then(|target| states.get(target.entity()).ok());
        let reason = if !current {
            "MCP source Profile was replaced"
        } else if page.is_none_or(|page| {
            page.generation != snapshot.generation || page.owner != Some(snapshot.owner)
        }) {
            "MCP snapshot page was retired"
        } else if !matches!(state, OperationState::Pending | OperationState::Running) {
            "MCP snapshot was canceled"
        } else if snapshot.sequence < current_seq {
            "MCP snapshot was superseded"
        } else {
            continue;
        };
        commands
            .entity(entity)
            .insert((Refused(reason.into()), OperationState::Canceled));
    }
}
