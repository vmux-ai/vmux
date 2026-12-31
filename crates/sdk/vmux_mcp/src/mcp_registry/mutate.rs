use std::path::PathBuf;
use std::str;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained};
use vmux_job::WorkerTaskFailed;

use vmux_tool::InventoryChanged;
use vmux_tool::io::{ReadFile, ReadFileOutcome, WriteFile, WriteFileOutcome};
use vmux_tool::state::Provider;

use super::{ApproveTrust, DeleteEntry, MCP_FILE_LIMIT, MutationOutcome, SaveEntry, Stage};
use crate::mcp_config::{ConfigFile, ServerOverride, TrustStore};

pub(super) struct MutatePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MutatePhase {
    Config,
    Trust,
}

impl Plugin for MutatePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (MutatePhase::Config, MutatePhase::Trust)
                .chain()
                .in_set(Stage::Mutate),
        )
        .add_systems(
            Update,
            (start_save, apply_save, start_delete, apply_delete)
                .chain()
                .in_set(MutatePhase::Config),
        )
        .add_systems(
            Update,
            (start_trust, apply_trust, finish_write)
                .chain()
                .in_set(MutatePhase::Trust),
        );
    }
}

#[derive(Component)]
struct MutationStarted;

#[derive(Component)]
struct SaveReadJob {
    path: PathBuf,
    id: String,
    entry: ServerOverride,
    summary: String,
}

#[derive(Component)]
struct DeleteReadJob {
    path: PathBuf,
    id: String,
    summary: String,
    ignore_missing: bool,
}

#[derive(Component)]
struct TrustReadJob {
    path: PathBuf,
    repo_root: String,
    id: String,
    digest: String,
}

#[derive(Component)]
struct PendingWrite {
    summary: String,
}

fn start_save(
    requests: Query<(Entity, &SaveEntry), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match crate::mcp_config::ValidatedServerId::try_from(request.id.as_str()) {
            Ok(id) => id.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<SaveEntry>()
                    .insert(MutationOutcome(Err(error.to_string())));
                continue;
            }
        };
        if let ServerOverride::Define(spec) = &request.entry
            && let Err(error) = <()>::try_from(spec)
        {
            commands
                .entity(entity)
                .remove::<SaveEntry>()
                .insert(MutationOutcome(Err(error.to_string())));
            continue;
        }
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP config for save"),
            OperationBundle::named("tool.mcp.save.read").running(),
            OperationRetained,
            ChildOf(entity),
            SaveReadJob {
                path: request.path.clone(),
                id,
                entry: request.entry.clone(),
                summary: request.summary.clone(),
            },
            ReadFile {
                path: request.path.clone(),
                limit: MCP_FILE_LIMIT,
            },
        ));
    }
}

fn apply_save(
    jobs: Query<
        (
            Entity,
            &ChildOf,
            &SaveReadJob,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        Or<(
            With<ReadFileOutcome>,
            With<WorkerTaskFailed<ReadFileOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (job, parent, save, outcome, failed) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut config = match (outcome, failed) {
            (Some(ReadFileOutcome(Ok(file))), _) => match &file.0 {
                Some(bytes) => match str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| ConfigFile::try_from(text).map_err(|error| error.to_string()))
                {
                    Ok(config) => config,
                    Err(error) => {
                        owner_commands
                            .remove::<(SaveEntry, MutationStarted)>()
                            .insert(MutationOutcome(Err(error)));
                        continue;
                    }
                },
                None => ConfigFile::default(),
            },
            (Some(ReadFileOutcome(Err(error))), _) => {
                owner_commands
                    .remove::<(SaveEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(error.clone())));
                continue;
            }
            (None, Some(failed)) => {
                owner_commands
                    .remove::<(SaveEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(failed.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        match (&save.entry, config.servers.get_mut(&save.id)) {
            (
                ServerOverride::Enable | ServerOverride::Disable,
                Some(ServerOverride::Define(spec)),
            ) => {
                let enabled = matches!(save.entry, ServerOverride::Enable);
                match spec {
                    crate::mcp_config::ServerSpec::Stdio {
                        enabled: target, ..
                    }
                    | crate::mcp_config::ServerSpec::Http {
                        enabled: target, ..
                    }
                    | crate::mcp_config::ServerSpec::Sse {
                        enabled: target, ..
                    } => *target = enabled,
                }
            }
            _ => {
                config.servers.insert(save.id.clone(), save.entry.clone());
            }
        }
        let encoded = match String::try_from(&config) {
            Ok(text) => text,
            Err(error) => {
                owner_commands
                    .remove::<(SaveEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP config"),
            OperationBundle::named("tool.mcp.save.write").running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: save.summary.clone(),
            },
            WriteFile {
                path: save.path.clone(),
                bytes: encoded.into_bytes(),
            },
        ));
    }
}

fn start_delete(
    requests: Query<(Entity, &DeleteEntry), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match crate::mcp_config::ValidatedServerId::try_from(request.id.as_str()) {
            Ok(id) => id.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<DeleteEntry>()
                    .insert(MutationOutcome(Err(error.to_string())));
                continue;
            }
        };
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP config for delete"),
            OperationBundle::named("tool.mcp.delete.read").running(),
            OperationRetained,
            ChildOf(entity),
            DeleteReadJob {
                path: request.path.clone(),
                id,
                summary: request.summary.clone(),
                ignore_missing: request.ignore_missing,
            },
            ReadFile {
                path: request.path.clone(),
                limit: MCP_FILE_LIMIT,
            },
        ));
    }
}

fn apply_delete(
    jobs: Query<
        (
            Entity,
            &ChildOf,
            &DeleteReadJob,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        Or<(
            With<ReadFileOutcome>,
            With<WorkerTaskFailed<ReadFileOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (job, parent, delete, outcome, failed) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut config = match (outcome, failed) {
            (Some(ReadFileOutcome(Ok(file))), _) => match &file.0 {
                Some(bytes) => match str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| ConfigFile::try_from(text).map_err(|error| error.to_string()))
                {
                    Ok(config) => config,
                    Err(error) => {
                        owner_commands
                            .remove::<(DeleteEntry, MutationStarted)>()
                            .insert(MutationOutcome(Err(error)));
                        continue;
                    }
                },
                None => ConfigFile::default(),
            },
            (Some(ReadFileOutcome(Err(error))), _) => {
                owner_commands
                    .remove::<(DeleteEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(error.clone())));
                continue;
            }
            (None, Some(failed)) => {
                owner_commands
                    .remove::<(DeleteEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(failed.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        if config.servers.remove(&delete.id).is_none() {
            let outcome = if delete.ignore_missing {
                Ok(delete.summary.clone())
            } else {
                Err(format!("MCP server not found: {}", delete.id))
            };
            owner_commands
                .remove::<(DeleteEntry, MutationStarted)>()
                .insert(MutationOutcome(outcome));
            continue;
        }
        let encoded = match String::try_from(&config) {
            Ok(text) => text,
            Err(error) => {
                owner_commands
                    .remove::<(DeleteEntry, MutationStarted)>()
                    .insert(MutationOutcome(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP config after delete"),
            OperationBundle::named("tool.mcp.delete.write").running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: delete.summary.clone(),
            },
            WriteFile {
                path: delete.path.clone(),
                bytes: encoded.into_bytes(),
            },
        ));
    }
}

fn start_trust(
    requests: Query<(Entity, &ApproveTrust), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match crate::mcp_config::ValidatedServerId::try_from(request.id.as_str()) {
            Ok(id) => id.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<ApproveTrust>()
                    .insert(MutationOutcome(Err(error.to_string())));
                continue;
            }
        };
        if request.repo_root.trim().is_empty() || request.digest.trim().is_empty() {
            commands
                .entity(entity)
                .remove::<ApproveTrust>()
                .insert(MutationOutcome(Err(
                    "repository root and digest are required".into(),
                )));
            continue;
        }
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP trust store"),
            OperationBundle::named("tool.mcp.trust.read").running(),
            OperationRetained,
            ChildOf(entity),
            TrustReadJob {
                path: request.trust_path.clone(),
                repo_root: request.repo_root.clone(),
                id,
                digest: request.digest.clone(),
            },
            ReadFile {
                path: request.trust_path.clone(),
                limit: MCP_FILE_LIMIT,
            },
        ));
    }
}

fn apply_trust(
    jobs: Query<
        (
            Entity,
            &ChildOf,
            &TrustReadJob,
            Option<&ReadFileOutcome>,
            Option<&WorkerTaskFailed<ReadFileOutcome>>,
        ),
        Or<(
            With<ReadFileOutcome>,
            With<WorkerTaskFailed<ReadFileOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (job, parent, trust, outcome, failed) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut store = match (outcome, failed) {
            (Some(ReadFileOutcome(Ok(file))), _) => match &file.0 {
                Some(bytes) => match str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| TrustStore::try_from(text).map_err(|error| error.to_string()))
                {
                    Ok(store) => store,
                    Err(error) => {
                        owner_commands
                            .remove::<(ApproveTrust, MutationStarted)>()
                            .insert(MutationOutcome(Err(error)));
                        continue;
                    }
                },
                None => TrustStore::default(),
            },
            (Some(ReadFileOutcome(Err(error))), _) => {
                owner_commands
                    .remove::<(ApproveTrust, MutationStarted)>()
                    .insert(MutationOutcome(Err(error.clone())));
                continue;
            }
            (None, Some(failed)) => {
                owner_commands
                    .remove::<(ApproveTrust, MutationStarted)>()
                    .insert(MutationOutcome(Err(failed.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        store
            .repositories
            .entry(trust.repo_root.clone())
            .or_default()
            .insert(trust.id.clone(), trust.digest.clone());
        let encoded = match String::try_from(&store) {
            Ok(text) => text,
            Err(error) => {
                owner_commands
                    .remove::<(ApproveTrust, MutationStarted)>()
                    .insert(MutationOutcome(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP trust store"),
            OperationBundle::named("tool.mcp.trust.write").running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: format!("{} trusted", trust.id),
            },
            WriteFile {
                path: trust.path.clone(),
                bytes: encoded.into_bytes(),
            },
        ));
    }
}

fn finish_write(
    jobs: Query<
        (
            Entity,
            &ChildOf,
            &PendingWrite,
            Option<&WriteFileOutcome>,
            Option<&WorkerTaskFailed<WriteFileOutcome>>,
        ),
        Or<(
            With<WriteFileOutcome>,
            With<WorkerTaskFailed<WriteFileOutcome>>,
        )>,
    >,
    mut changed: MessageWriter<InventoryChanged>,
    mut commands: Commands,
) {
    for (job, parent, write, outcome, failed) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let outcome = match (outcome, failed) {
            (Some(WriteFileOutcome(Ok(()))), _) => {
                changed.write(InventoryChanged(Provider::new("mcp")));
                Ok(write.summary.clone())
            }
            (Some(WriteFileOutcome(Err(error))), _) => Err(error.clone()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        if let Ok(mut owner_commands) = commands.get_entity(owner) {
            owner_commands
                .remove::<(SaveEntry, DeleteEntry, ApproveTrust, MutationStarted)>()
                .insert(MutationOutcome(outcome));
        }
    }
}
