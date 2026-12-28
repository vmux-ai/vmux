use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, On};
use vmux_vm::{EngineClient, Owner};

use crate::platform::EngineLogs;

use super::{
    AdmitOperation, Configure, Configured, Inspect, LogText, Mutation, ReadLogs, Start, Started,
    StatusRead, Stop, Stopped,
};

pub(super) struct EngineControlPlugin;

impl Plugin for EngineControlPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(start)
            .add_observer(stop)
            .add_observer(inspect)
            .add_observer(logs)
            .add_observer(configure);
    }
}

fn start(trigger: On<Start>, mut commands: Commands) {
    let request = trigger.event();
    let owned_request = Start {
        entity: request.entity,
        target: request.target.clone(),
        ownership: request.ownership,
    };
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.start",
        mutation: Some(Mutation {
            starting: true,
            stopping: false,
        }),
        work: move |helper: PathBuf, owner: Owner| {
            Started::try_from((&owned_request, helper.as_path(), &owner))
        },
        result: PhantomData::<Started>,
    });
}

fn stop(trigger: On<Stop>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.stop",
        mutation: Some(Mutation {
            starting: false,
            stopping: true,
        }),
        work: move |_, _| {
            let client = EngineClient::new(settings);
            client.stop().map(|()| Stopped(client.status()))
        },
        result: PhantomData::<Stopped>,
    });
}

fn inspect(trigger: On<Inspect>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.status",
        mutation: None,
        work: move |_, _| Ok(StatusRead(EngineClient::new(settings).status())),
        result: PhantomData::<StatusRead>,
    });
}

fn logs(trigger: On<ReadLogs>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.logs",
        mutation: None,
        work: move |_, _| EngineLogs::try_from(&settings).map(|logs| LogText(logs.0)),
        result: PhantomData::<LogText>,
    });
}

fn configure(trigger: On<Configure>, mut commands: Commands) {
    let request = trigger.event();
    let settings = request.target.settings.clone();
    commands.queue(AdmitOperation {
        entity: request.entity,
        target: request.target.clone(),
        name: "container.configure",
        mutation: Some(Mutation {
            starting: false,
            stopping: false,
        }),
        work: move |_, _| EngineClient::new(settings).configure().map(Configured),
        result: PhantomData::<Configured>,
    });
}
