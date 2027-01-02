use std::collections::HashSet;
use std::env;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::ClientMessage;
use vmux_contract::session::provider::{
    Capability as CatalogCapability, Generation as CatalogGeneration, Origin as CatalogOrigin,
    Read as CatalogRead, Source as CatalogSource,
};
use vmux_contract::session::{AgentFamily, AgentId};
use vmux_ecs::EntityTarget;
use vmux_manifest::settings::DefaultShell;
use vmux_store::Save;
use vmux_transport::ServiceConnected;

use crate::AgentSettings;

use super::{
    AcpCatalogRead, CatalogBatch, CatalogBinding, CatalogControl, CatalogPhase, CatalogPreparing,
    CatalogQueued,
};
use crate::host::acp::AcpLaunch;
use crate::host::acp::installed::{Checked, InstalledAgent};
use crate::host::acp::installed_launch;
use crate::host::acp::registry::RegistryAgent;

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (begin, installed).chain().in_set(CatalogPhase::Begin),
        )
        .add_systems(Update, configured.in_set(CatalogPhase::Configure))
        .add_systems(Update, collect.in_set(CatalogPhase::Prepared));
    }
}

fn begin(
    connected: Query<(), With<ServiceConnected>>,
    operations: Query<&vmux_ecs::OperationState, With<AcpCatalogRead>>,
    settings: Query<&AgentSettings>,
    default_shells: Query<&DefaultShell>,
    mut state: Single<(Entity, &mut CatalogControl)>,
    sources: Query<(Entity, &CatalogOrigin), With<CatalogSource>>,
    mut commands: Commands,
) {
    let (entity, control) = &mut *state;
    if !control.active
        || !control.refresh
        || connected.is_empty()
        || operations.iter().any(|status| {
            matches!(
                status,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
        })
    {
        return;
    }
    if settings.is_empty() {
        return;
    }
    let Some(cwd) = vmux_path::UserHome::try_from(())
        .ok()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .or_else(|| env::current_dir().ok().filter(|path| path.is_dir()))
    else {
        return;
    };
    control.refresh = false;
    let Some(generation) = control.generation.checked_add(1) else {
        for (source, origin) in &sources {
            if *origin != CatalogOrigin::Acp {
                continue;
            }
            commands.entity(source).insert(CatalogCapability::Failed);
            if let Ok(error) = vmux_ecs::OperationError::try_from("catalog generation exhausted") {
                commands.entity(source).insert(error);
            }
        }
        return;
    };
    control.generation = generation;
    commands.entity(*entity).insert(CatalogBatch {
        generation,
        shell: default_shells
            .iter()
            .next()
            .map(|s| s.0.clone())
            .unwrap_or_else(|| DefaultShell::default().0),
        cwd,
    });
}

fn installed(
    batches: Query<&CatalogBatch>,
    agents: Query<(Entity, &RegistryAgent, &Checked), With<InstalledAgent>>,
    sources: Query<(Entity, &AgentId, &CatalogOrigin), With<CatalogSource>>,
    mut state: Single<&mut CatalogControl>,
    mut commands: Commands,
) {
    let Ok(batch) = batches.single() else {
        return;
    };
    for (agent_entity, agent, checked) in &agents {
        let Some((source, _, _)) = sources
            .iter()
            .find(|(_, id, origin)| **origin == CatalogOrigin::Acp && id.0 == agent.id)
        else {
            continue;
        };
        commands.entity(source).insert((
            Name::new(agent.name.clone()),
            CatalogGeneration(batch.generation),
        ));
        let Some(wire_id) = state.next_request_id.checked_add(1) else {
            commands.entity(source).insert(CatalogCapability::Failed);
            if let Ok(error) = vmux_ecs::OperationError::try_from("catalog wire ID exhausted") {
                commands.entity(source).insert(error);
            }
            continue;
        };
        state.next_request_id = wire_id;
        let operation = commands
            .spawn((
                AcpCatalogRead,
                CatalogBinding {
                    agent: agent_entity,
                },
                checked.clone(),
                CatalogRead {
                    generation: batch.generation,
                    wire_id,
                },
                vmux_ecs::OperationBundle::named("provider catalog"),
                ChildOf(source),
            ))
            .id();
        commands
            .entity(source)
            .insert((
                CatalogCapability::Pending,
                EntityTarget::<CatalogRead>::new(operation),
            ))
            .remove::<Save>();
        let preparation = commands
            .spawn((
                Name::new(format!("Prepare installed ACP catalog {}", agent.id)),
                vmux_ecs::OperationBundle::named("acp.catalog.prepare"),
                vmux_ecs::OperationRetained,
                vmux_ecs::OperationTarget::new(operation),
                installed_launch::Preparation {
                    agent: agent_entity,
                    shell: batch.shell.clone(),
                },
                checked.clone(),
            ))
            .id();
        commands.entity(operation).insert(CatalogPreparing {
            preparation,
            agent: agent.id.clone(),
            name: agent.name.clone(),
            cwd: batch.cwd.clone(),
        });
    }
}

fn configured(
    batches: Query<(Entity, &CatalogBatch)>,
    agents: Query<&RegistryAgent, With<InstalledAgent>>,
    sources: Query<(Entity, &AgentId, &CatalogOrigin), With<CatalogSource>>,
    settings: Query<&AgentSettings>,
    mut state: Single<&mut CatalogControl>,
    mut commands: Commands,
) {
    let Ok((batch_entity, batch)) = batches.single() else {
        return;
    };
    let Some(settings) = settings.iter().next() else {
        commands.entity(batch_entity).remove::<CatalogBatch>();
        return;
    };
    let mut present = HashSet::new();
    let mut families = HashSet::new();
    for agent in &agents {
        present.insert(agent.id.clone());
        families.insert(AgentFamily::from(agent.id.as_str()));
    }
    for config in &settings.acp {
        if config.command.trim().is_empty()
            || present.contains(&config.id)
            || families.contains(&AgentFamily::from(config.id.as_str()))
        {
            continue;
        }
        present.insert(config.id.clone());
        let Some((source, _, _)) = sources
            .iter()
            .find(|(_, id, origin)| **origin == CatalogOrigin::Acp && id.0 == config.id)
        else {
            continue;
        };
        commands.entity(source).insert((
            Name::new(config.name.clone()),
            CatalogGeneration(batch.generation),
        ));
        let launch = match AcpLaunch::try_from((config, batch.shell.as_str())) {
            Ok(launch) => launch,
            Err(error) => {
                tracing::debug!("configured ACP catalog skipped for {}: {error}", config.id);
                commands.entity(source).insert(CatalogCapability::Failed);
                if let Ok(error) = vmux_ecs::OperationError::try_from(error) {
                    commands.entity(source).insert(error);
                }
                continue;
            }
        };
        let Some(wire_id) = state.next_request_id.checked_add(1) else {
            commands.entity(source).insert(CatalogCapability::Failed);
            if let Ok(error) = vmux_ecs::OperationError::try_from("catalog wire ID exhausted") {
                commands.entity(source).insert(error);
            }
            continue;
        };
        state.next_request_id = wire_id;
        let operation = commands
            .spawn((
                AcpCatalogRead,
                CatalogRead {
                    generation: batch.generation,
                    wire_id,
                },
                vmux_ecs::OperationBundle::named("provider catalog"),
                ChildOf(source),
            ))
            .id();
        commands
            .entity(source)
            .insert((
                CatalogCapability::Pending,
                EntityTarget::<CatalogRead>::new(operation),
            ))
            .remove::<Save>();
        let cwd = config
            .cwd
            .as_deref()
            .filter(|path| path.is_dir())
            .unwrap_or(&batch.cwd);
        commands
            .entity(operation)
            .insert(CatalogQueued(ClientMessage::ListAcpSessions {
                request_id: wire_id,
                agent_id: config.id.clone(),
                agent_name: config.name.clone(),
                command: launch.command,
                args: launch.args,
                env: launch.env,
                cwd: cwd.to_string_lossy().into_owned(),
            }));
    }
    commands.entity(batch_entity).remove::<CatalogBatch>();
}

fn collect(
    operations: Populated<(
        Entity,
        &CatalogPreparing,
        &CatalogRead,
        &ChildOf,
        &vmux_ecs::OperationState,
    )>,
    preparations: Query<&installed_launch::Completed>,
    mut commands: Commands,
) {
    for (entity, preparing, read, parent, state) in &operations {
        let Ok(result) = preparations.get(preparing.preparation) else {
            continue;
        };
        if !matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        commands.entity(entity).remove::<CatalogPreparing>();
        match &result.0 {
            Ok(launch) => {
                commands
                    .entity(entity)
                    .insert(CatalogQueued(ClientMessage::ListAcpSessions {
                        request_id: read.wire_id,
                        agent_id: preparing.agent.clone(),
                        agent_name: preparing.name.clone(),
                        command: launch.command.clone(),
                        args: launch.args.clone(),
                        env: launch.env.clone(),
                        cwd: preparing.cwd.to_string_lossy().into_owned(),
                    }));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(vmux_ecs::OperationState::Failed);
                commands
                    .entity(parent.parent())
                    .insert(CatalogCapability::Failed)
                    .remove::<EntityTarget<CatalogRead>>();
                if let Ok(error) = vmux_ecs::OperationError::try_from(error.clone()) {
                    commands.entity(parent.parent()).insert(error);
                }
            }
        }
    }
}
