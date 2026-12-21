use std::io;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::On;
use bevy_tasks::IoTaskPool;
use vmux_vm::{DockerClient, EngineClient, SettingsPaths};

use super::{
    Admission, Changed, ControlTask, Mutation, RemoveContainers, RestartContainers,
    StartContainers, StopContainers,
};

pub(super) struct ContainerOperationsPlugin;

impl Plugin for ContainerOperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(start)
            .add_observer(stop)
            .add_observer(restart)
            .add_observer(remove);
    }
}

fn start(trigger: On<StartContainers>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, helper, owner, wake)) = admission.accept::<Changed>(
        request.entity,
        &request.target,
        "container.control",
        Some(Mutation {
            starting: true,
            stopping: false,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let client = EngineClient::new(settings.clone());
            let result = if client.status().docker_ready {
                Ok(())
            } else {
                client.start_owned(&helper, &owner).map(|_| ())
            };
            let result = match result {
                Ok(()) => DockerClient::new(&SettingsPaths::from(&settings).socket)
                    .start_many_owned(&ids, &owner)
                    .map(|()| Changed),
                Err(error) => Err(error),
            };
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}

fn stop(trigger: On<StopContainers>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) = admission.accept::<Changed>(
        request.entity,
        &request.target,
        "container.control",
        Some(Mutation {
            starting: false,
            stopping: false,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.stop(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if let Some(wake) = wake {
                wake.wake();
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        })));
}

fn restart(trigger: On<RestartContainers>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) = admission.accept::<Changed>(
        request.entity,
        &request.target,
        "container.control",
        Some(Mutation {
            starting: false,
            stopping: false,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.restart(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if let Some(wake) = wake {
                wake.wake();
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        })));
}

fn remove(trigger: On<RemoveContainers>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) = admission.accept::<Changed>(
        request.entity,
        &request.target,
        "container.control",
        Some(Mutation {
            starting: false,
            stopping: false,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.remove(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if let Some(wake) = wake {
                wake.wake();
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        })));
}
