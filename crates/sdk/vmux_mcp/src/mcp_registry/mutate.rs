use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationRetained};
use vmux_job::{JobRequest, JobResult};

use vmux_tool::ToolInventoryChanged;
use vmux_tool::io::{ReadFile, WriteFile};
use vmux_tool::state::ToolProvider;

use super::{
    MCP_FILE_LIMIT, McpApproveTrust, McpDeleteEntry, McpMutationResult, McpSaveEntry, Stage,
};
use crate::mcp_config::{McpConfigFile, McpServerOverride, McpTrustStore};

pub(super) struct MutatePlugin;

impl Plugin for MutatePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                start_save,
                apply_save,
                start_delete,
                apply_delete,
                start_trust,
                apply_trust,
                finish_write,
            )
                .chain()
                .in_set(Stage::Mutate),
        );
    }
}

#[derive(Component)]
struct MutationStarted;

#[derive(Component)]
struct SaveReadJob {
    path: PathBuf,
    id: String,
    entry: McpServerOverride,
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
    requests: Query<(Entity, &McpSaveEntry), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match McpConfigFile::validate_server_id(&request.id) {
            Ok(id) => id,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<McpSaveEntry>()
                    .insert(McpMutationResult(Err(error.to_string())));
                continue;
            }
        };
        if let McpServerOverride::Define(spec) = &request.entry
            && let Err(error) = spec.validate()
        {
            commands
                .entity(entity)
                .remove::<McpSaveEntry>()
                .insert(McpMutationResult(Err(error.to_string())));
            continue;
        }
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP config for save"),
            Operation::bundle("tool.mcp.save.read").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            SaveReadJob {
                path: request.path.clone(),
                id,
                entry: request.entry.clone(),
                summary: request.summary.clone(),
            },
            JobRequest(ReadFile {
                path: request.path.clone(),
                limit: MCP_FILE_LIMIT,
            }),
        ));
    }
}

fn apply_save(
    jobs: Query<(Entity, &ChildOf, &SaveReadJob, &JobResult<ReadFile>)>,
    mut commands: Commands,
) {
    for (job, parent, save, result) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut config = match &result.0 {
            Ok(Ok(file)) => match &file.0 {
                Some(bytes) => match std::str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| McpConfigFile::parse(text).map_err(|error| error.to_string()))
                {
                    Ok(config) => config,
                    Err(error) => {
                        owner_commands
                            .remove::<(McpSaveEntry, MutationStarted)>()
                            .insert(McpMutationResult(Err(error)));
                        continue;
                    }
                },
                None => McpConfigFile::default(),
            },
            Ok(Err(error)) | Err(error) => {
                owner_commands
                    .remove::<(McpSaveEntry, MutationStarted)>()
                    .insert(McpMutationResult(Err(error.clone())));
                continue;
            }
        };
        match (&save.entry, config.servers.get_mut(&save.id)) {
            (
                McpServerOverride::Enable | McpServerOverride::Disable,
                Some(McpServerOverride::Define(spec)),
            ) => {
                let enabled = matches!(save.entry, McpServerOverride::Enable);
                match spec {
                    crate::mcp_config::McpServerSpec::Stdio {
                        enabled: target, ..
                    }
                    | crate::mcp_config::McpServerSpec::Http {
                        enabled: target, ..
                    }
                    | crate::mcp_config::McpServerSpec::Sse {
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
                    .remove::<(McpSaveEntry, MutationStarted)>()
                    .insert(McpMutationResult(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP config"),
            Operation::bundle("tool.mcp.save.write").unwrap().running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: save.summary.clone(),
            },
            JobRequest(WriteFile {
                path: save.path.clone(),
                bytes: encoded.into_bytes(),
            }),
        ));
    }
}

fn start_delete(
    requests: Query<(Entity, &McpDeleteEntry), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match McpConfigFile::validate_server_id(&request.id) {
            Ok(id) => id,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<McpDeleteEntry>()
                    .insert(McpMutationResult(Err(error.to_string())));
                continue;
            }
        };
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP config for delete"),
            Operation::bundle("tool.mcp.delete.read").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            DeleteReadJob {
                path: request.path.clone(),
                id,
                summary: request.summary.clone(),
                ignore_missing: request.ignore_missing,
            },
            JobRequest(ReadFile {
                path: request.path.clone(),
                limit: MCP_FILE_LIMIT,
            }),
        ));
    }
}

fn apply_delete(
    jobs: Query<(Entity, &ChildOf, &DeleteReadJob, &JobResult<ReadFile>)>,
    mut commands: Commands,
) {
    for (job, parent, delete, result) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut config = match &result.0 {
            Ok(Ok(file)) => match &file.0 {
                Some(bytes) => match std::str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| McpConfigFile::parse(text).map_err(|error| error.to_string()))
                {
                    Ok(config) => config,
                    Err(error) => {
                        owner_commands
                            .remove::<(McpDeleteEntry, MutationStarted)>()
                            .insert(McpMutationResult(Err(error)));
                        continue;
                    }
                },
                None => McpConfigFile::default(),
            },
            Ok(Err(error)) | Err(error) => {
                owner_commands
                    .remove::<(McpDeleteEntry, MutationStarted)>()
                    .insert(McpMutationResult(Err(error.clone())));
                continue;
            }
        };
        if config.servers.remove(&delete.id).is_none() {
            let outcome = if delete.ignore_missing {
                Ok(delete.summary.clone())
            } else {
                Err(format!("MCP server not found: {}", delete.id))
            };
            owner_commands
                .remove::<(McpDeleteEntry, MutationStarted)>()
                .insert(McpMutationResult(outcome));
            continue;
        }
        let encoded = match String::try_from(&config) {
            Ok(text) => text,
            Err(error) => {
                owner_commands
                    .remove::<(McpDeleteEntry, MutationStarted)>()
                    .insert(McpMutationResult(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP config after delete"),
            Operation::bundle("tool.mcp.delete.write")
                .unwrap()
                .running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: delete.summary.clone(),
            },
            JobRequest(WriteFile {
                path: delete.path.clone(),
                bytes: encoded.into_bytes(),
            }),
        ));
    }
}

fn start_trust(
    requests: Query<(Entity, &McpApproveTrust), Without<MutationStarted>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let id = match McpConfigFile::validate_server_id(&request.id) {
            Ok(id) => id,
            Err(error) => {
                commands
                    .entity(entity)
                    .remove::<McpApproveTrust>()
                    .insert(McpMutationResult(Err(error.to_string())));
                continue;
            }
        };
        if request.repo_root.trim().is_empty() || request.digest.trim().is_empty() {
            commands
                .entity(entity)
                .remove::<McpApproveTrust>()
                .insert(McpMutationResult(Err(
                    "repository root and digest are required".into(),
                )));
            continue;
        }
        commands.entity(entity).insert(MutationStarted);
        commands.spawn((
            Name::new("Read MCP trust store"),
            Operation::bundle("tool.mcp.trust.read").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            TrustReadJob {
                path: request.trust_path.clone(),
                repo_root: request.repo_root.clone(),
                id,
                digest: request.digest.clone(),
            },
            JobRequest(ReadFile {
                path: request.trust_path.clone(),
                limit: MCP_FILE_LIMIT,
            }),
        ));
    }
}

fn apply_trust(
    jobs: Query<(Entity, &ChildOf, &TrustReadJob, &JobResult<ReadFile>)>,
    mut commands: Commands,
) {
    for (job, parent, trust, result) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let Ok(mut owner_commands) = commands.get_entity(owner) else {
            continue;
        };
        let mut store = match &result.0 {
            Ok(Ok(file)) => match &file.0 {
                Some(bytes) => match std::str::from_utf8(bytes)
                    .map_err(|error| error.to_string())
                    .and_then(|text| McpTrustStore::parse(text).map_err(|error| error.to_string()))
                {
                    Ok(store) => store,
                    Err(error) => {
                        owner_commands
                            .remove::<(McpApproveTrust, MutationStarted)>()
                            .insert(McpMutationResult(Err(error)));
                        continue;
                    }
                },
                None => McpTrustStore::default(),
            },
            Ok(Err(error)) | Err(error) => {
                owner_commands
                    .remove::<(McpApproveTrust, MutationStarted)>()
                    .insert(McpMutationResult(Err(error.clone())));
                continue;
            }
        };
        store.trust(
            trust.repo_root.clone(),
            trust.id.clone(),
            trust.digest.clone(),
        );
        let encoded = match String::try_from(&store) {
            Ok(text) => text,
            Err(error) => {
                owner_commands
                    .remove::<(McpApproveTrust, MutationStarted)>()
                    .insert(McpMutationResult(Err(error)));
                continue;
            }
        };
        commands.spawn((
            Name::new("Write MCP trust store"),
            Operation::bundle("tool.mcp.trust.write").unwrap().running(),
            OperationRetained,
            ChildOf(owner),
            PendingWrite {
                summary: format!("{} trusted", trust.id),
            },
            JobRequest(WriteFile {
                path: trust.path.clone(),
                bytes: encoded.into_bytes(),
            }),
        ));
    }
}

fn finish_write(
    jobs: Query<(Entity, &ChildOf, &PendingWrite, &JobResult<WriteFile>)>,
    mut changed: MessageWriter<ToolInventoryChanged>,
    mut commands: Commands,
) {
    for (job, parent, write, result) in &jobs {
        commands.entity(job).despawn();
        let owner = parent.parent();
        let outcome = match &result.0 {
            Ok(Ok(())) => {
                changed.write(ToolInventoryChanged(ToolProvider::new("mcp")));
                Ok(write.summary.clone())
            }
            Ok(Err(error)) | Err(error) => Err(error.clone()),
        };
        if let Ok(mut owner_commands) = commands.get_entity(owner) {
            owner_commands
                .remove::<(
                    McpSaveEntry,
                    McpDeleteEntry,
                    McpApproveTrust,
                    MutationStarted,
                )>()
                .insert(McpMutationResult(outcome));
        }
    }
}
