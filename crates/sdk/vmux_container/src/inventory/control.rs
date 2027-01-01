use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_vm::Settings;

use crate::control::{
    Changed, Finished, RemoveContainers, RestartContainers, StartContainers, StopContainers, Target,
};
use crate::host::{EngineView, Observed, Session};
use crate::{
    RemoveContainersRequest, RestartContainersRequest, StartContainersRequest,
    StopContainersRequest,
};

use super::{EntryRow, Record};

pub(super) struct InventoryControlPlugin;

impl Plugin for InventoryControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (start, stop, restart, remove));
    }
}

fn start(
    mut requests: PopulatedMessageReader<StartContainersRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Record>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, _)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) || request.ids.is_empty() {
            continue;
        }
        let mut missing = None;
        for id in &request.ids {
            if !entries
                .iter()
                .any(|row| row.parent.parent() == entity && row.id.0 == *id)
            {
                missing = Some(id.clone());
                break;
            }
        }
        if let Some(id) = missing {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        commands.trigger(StartContainers {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
            ids: request.ids.clone(),
        });
    }
}

fn stop(
    mut requests: PopulatedMessageReader<StopContainersRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Record>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, observed)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) || request.ids.is_empty() {
            continue;
        }
        if !(observed.0.docker_ready
            || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err("Docker is not ready".into()),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        let mut missing = None;
        for id in &request.ids {
            if !entries
                .iter()
                .any(|row| row.parent.parent() == entity && row.id.0 == *id)
            {
                missing = Some(id.clone());
                break;
            }
        }
        if let Some(id) = missing {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        commands.trigger(StopContainers {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
            ids: request.ids.clone(),
        });
    }
}

fn restart(
    mut requests: PopulatedMessageReader<RestartContainersRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Record>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, observed)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) || request.ids.is_empty() {
            continue;
        }
        if !(observed.0.docker_ready
            || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err("Docker is not ready".into()),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        let mut missing = None;
        for id in &request.ids {
            if !entries
                .iter()
                .any(|row| row.parent.parent() == entity && row.id.0 == *id)
            {
                missing = Some(id.clone());
                break;
            }
        }
        if let Some(id) = missing {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        commands.trigger(RestartContainers {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
            ids: request.ids.clone(),
        });
    }
}

fn remove(
    mut requests: PopulatedMessageReader<RemoveContainersRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Record>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, observed)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) || request.ids.is_empty() {
            continue;
        }
        if !(observed.0.docker_ready
            || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err("Docker is not ready".into()),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        let mut missing = None;
        for id in &request.ids {
            if !entries
                .iter()
                .any(|row| row.parent.parent() == entity && row.id.0 == *id)
            {
                missing = Some(id.clone());
                break;
            }
        }
        if let Some(id) = missing {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: request.target,
            });
            continue;
        }
        commands.trigger(RemoveContainers {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
            ids: request.ids.clone(),
        });
    }
}
