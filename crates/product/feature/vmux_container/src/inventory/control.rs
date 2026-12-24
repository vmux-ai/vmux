use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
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

use super::{Catalog, Entry, EntryRow};

pub(super) struct InventoryControlPlugin;

impl Plugin for InventoryControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(start)
            .add_observer(stop)
            .add_observer(restart)
            .add_observer(remove);
    }
}

#[derive(SystemParam)]
struct ControlInputs<'w, 's> {
    pages: Query<'w, 's, (), With<PageView>>,
    engines: Query<'w, 's, (Entity, &'static Settings, &'static Observed), With<EngineView>>,
    entries: Query<'w, 's, EntryRow, With<Entry>>,
    commands: Commands<'w, 's>,
}

impl ControlInputs<'_, '_> {
    fn validate(
        &mut self,
        page: Entity,
        ids: &[String],
        needs_ready: bool,
    ) -> Option<(Entity, Target)> {
        if !self.pages.contains(page) || ids.is_empty() {
            return None;
        }
        let Ok((entity, settings, observed)) = self.engines.single() else {
            return None;
        };
        if needs_ready
            && !(observed.0.docker_ready
                || (observed.0.running && observed.0.phase == vmux_vm::Phase::Ready))
        {
            self.commands.trigger(Finished::<Changed> {
                entity,
                result: Err("Docker is not ready".into()),
                mutates: true,
                requester: page,
            });
            return None;
        }
        for id in ids {
            if !Catalog(&self.entries).contains(entity, id) {
                self.commands.trigger(Finished::<Changed> {
                    entity,
                    result: Err(format!("container {id} is no longer present")),
                    mutates: true,
                    requester: page,
                });
                return None;
            }
        }
        Some((
            entity,
            Target {
                reply: entity,
                settings: settings.clone(),
                requester: page,
            },
        ))
    }
}

fn start(trigger: On<UiEvent<ContainerChangeStartRequest>>, mut inputs: ControlInputs) {
    let event = trigger.event();
    let Some((entity, target)) = inputs.validate(event.page, &event.payload.ids, false) else {
        return;
    };
    inputs.commands.trigger(StartContainers {
        entity,
        target,
        ids: event.payload.ids.clone(),
    });
}

fn stop(trigger: On<UiEvent<ContainerChangeStopRequest>>, mut inputs: ControlInputs) {
    let event = trigger.event();
    let Some((entity, target)) = inputs.validate(event.page, &event.payload.ids, true) else {
        return;
    };
    inputs.commands.trigger(StopContainers {
        entity,
        target,
        ids: event.payload.ids.clone(),
    });
}

fn restart(trigger: On<UiEvent<ContainerChangeRestartRequest>>, mut inputs: ControlInputs) {
    let event = trigger.event();
    let Some((entity, target)) = inputs.validate(event.page, &event.payload.ids, true) else {
        return;
    };
    inputs.commands.trigger(RestartContainers {
        entity,
        target,
        ids: event.payload.ids.clone(),
    });
}

fn remove(trigger: On<UiEvent<ContainerChangeRemoveRequest>>, mut inputs: ControlInputs) {
    let event = trigger.event();
    let Some((entity, target)) = inputs.validate(event.page, &event.payload.ids, true) else {
        return;
    };
    inputs.commands.trigger(RemoveContainers {
        entity,
        target,
        ids: event.payload.ids.clone(),
    });
}
