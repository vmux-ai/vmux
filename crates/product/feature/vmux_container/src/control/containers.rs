use std::io;
use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, On};
use vmux_vm::{DockerClient, EngineClient, Owner, SettingsPaths};

use super::{
    AdmitOperation, Changed, Mutation, RemoveContainers, RestartContainers, StartContainers,
    StopContainers,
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

fn start(trigger: On<StartContainers>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.control",
        mutation: Some(Mutation {
            starting: true,
            stopping: false,
        }),
        work: move |helper: PathBuf, owner: Owner| {
            let client = EngineClient::new(settings.clone());
            let result = if client.status().docker_ready {
                Ok(())
            } else {
                client.start_owned(&helper, &owner).map(|_| ())
            };
            match result {
                Ok(()) => DockerClient::new(&SettingsPaths::from(&settings).socket)
                    .start_many_owned(&ids, &owner)
                    .map(|()| Changed),
                Err(error) => Err(error),
            }
        },
        result: PhantomData::<Changed>,
    });
}

fn stop(trigger: On<StopContainers>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.control",
        mutation: Some(Mutation {
            starting: false,
            stopping: false,
        }),
        work: move |_, _| {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.stop(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        },
        result: PhantomData::<Changed>,
    });
}

fn restart(trigger: On<RestartContainers>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.control",
        mutation: Some(Mutation {
            starting: false,
            stopping: false,
        }),
        work: move |_, _| {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.restart(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        },
        result: PhantomData::<Changed>,
    });
}

fn remove(trigger: On<RemoveContainers>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    let ids = request.ids.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.control",
        mutation: Some(Mutation {
            starting: false,
            stopping: false,
        }),
        work: move |_, _| {
            let docker = DockerClient::new(&SettingsPaths::from(&settings).socket);
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = docker.remove(&id) {
                    errors.push(format!("{id}: {error}"));
                }
            }
            if errors.is_empty() {
                Ok(Changed)
            } else {
                Err(io::Error::other(errors.join("\n")))
            }
        },
        result: PhantomData::<Changed>,
    });
}
