use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;
use vmux_vm::Settings;

use crate::control::{
    Changed, Finished, RemoveContainers, RestartContainers, StartContainers, StopContainers, Target,
};
use crate::event::{
    ContainerChangeRemoveRequest, ContainerChangeRestartRequest, ContainerChangeStartRequest,
    ContainerChangeStopRequest,
};
use crate::host::{EngineView, Observed, PageView};

use super::{Entry, EntryRow};

pub(super) struct InventoryControlPlugin;

impl Plugin for InventoryControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(start)
            .add_observer(stop)
            .add_observer(restart)
            .add_observer(remove);
    }
}

fn start(
    trigger: On<UiEvent<ContainerChangeStartRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Entry>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.page) || event.payload.ids.is_empty() {
        return;
    }
    let Ok((entity, settings, _)) = engines.single() else {
        return;
    };
    for id in &event.payload.ids {
        if !entries
            .iter()
            .any(|row| row.parent.parent() == entity && row.id.0 == *id)
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: event.page,
            });
            return;
        }
    }
    commands.trigger(StartContainers {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: event.page,
        },
        ids: event.payload.ids.clone(),
    });
}

fn stop(
    trigger: On<UiEvent<ContainerChangeStopRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Entry>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.page) || event.payload.ids.is_empty() {
        return;
    }
    let Ok((entity, settings, observed)) = engines.single() else {
        return;
    };
    if !(observed.0.docker_ready
        || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
    {
        commands.trigger(Finished::<Changed> {
            entity,
            result: Err("Docker is not ready".into()),
            mutates: true,
            requester: event.page,
        });
        return;
    }
    for id in &event.payload.ids {
        if !entries
            .iter()
            .any(|row| row.parent.parent() == entity && row.id.0 == *id)
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: event.page,
            });
            return;
        }
    }
    commands.trigger(StopContainers {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: event.page,
        },
        ids: event.payload.ids.clone(),
    });
}

fn restart(
    trigger: On<UiEvent<ContainerChangeRestartRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Entry>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.page) || event.payload.ids.is_empty() {
        return;
    }
    let Ok((entity, settings, observed)) = engines.single() else {
        return;
    };
    if !(observed.0.docker_ready
        || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
    {
        commands.trigger(Finished::<Changed> {
            entity,
            result: Err("Docker is not ready".into()),
            mutates: true,
            requester: event.page,
        });
        return;
    }
    for id in &event.payload.ids {
        if !entries
            .iter()
            .any(|row| row.parent.parent() == entity && row.id.0 == *id)
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: event.page,
            });
            return;
        }
    }
    commands.trigger(RestartContainers {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: event.page,
        },
        ids: event.payload.ids.clone(),
    });
}

fn remove(
    trigger: On<UiEvent<ContainerChangeRemoveRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed), With<EngineView>>,
    entries: Query<EntryRow, With<Entry>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.page) || event.payload.ids.is_empty() {
        return;
    }
    let Ok((entity, settings, observed)) = engines.single() else {
        return;
    };
    if !(observed.0.docker_ready
        || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
    {
        commands.trigger(Finished::<Changed> {
            entity,
            result: Err("Docker is not ready".into()),
            mutates: true,
            requester: event.page,
        });
        return;
    }
    for id in &event.payload.ids {
        if !entries
            .iter()
            .any(|row| row.parent.parent() == entity && row.id.0 == *id)
        {
            commands.trigger(Finished::<Changed> {
                entity,
                result: Err(format!("container {id} is no longer present")),
                mutates: true,
                requester: event.page,
            });
            return;
        }
    }
    commands.trigger(RemoveContainers {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: event.page,
        },
        ids: event.payload.ids.clone(),
    });
}
