use std::io;
use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, On};
use vmux_vm::{
    ContainerRemoved, ContainerRestarted, ContainerStopped, DockerClient, Owner, SettingsPaths,
    Status,
};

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
            let result = if Status::from(&settings).docker_ready {
                Ok(())
            } else {
                Status::try_from((&settings, helper.as_path(), &owner)).map(|_| ())
            };
            match result {
                Ok(()) => {
                    let docker =
                        DockerClient::from(SettingsPaths::from(&settings).socket.as_path());
                    DockerClient::try_from((&docker, ids.as_slice(), &owner)).map(|_| Changed)
                }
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
            let docker = DockerClient::from(SettingsPaths::from(&settings).socket.as_path());
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = ContainerStopped::try_from((&docker, id.as_str())) {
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
            let docker = DockerClient::from(SettingsPaths::from(&settings).socket.as_path());
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = ContainerRestarted::try_from((&docker, id.as_str())) {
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
            let docker = DockerClient::from(SettingsPaths::from(&settings).socket.as_path());
            let mut errors = Vec::new();
            for id in ids {
                if let Err(error) = ContainerRemoved::try_from((&docker, id.as_str())) {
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
