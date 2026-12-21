use bevy_app::{App, Plugin};
use bevy_ecs::prelude::On;
use bevy_tasks::IoTaskPool;
use vmux_vm::EngineClient;

use crate::platform::{ContainerPlatform, Host};

use super::{
    Admission, Configure, Configured, ControlTask, Inspect, LogText, Mutation, ReadLogs, Start,
    Started, StatusRead, Stop, Stopped,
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

fn start(trigger: On<Start>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, helper, owner, wake)) = admission.accept::<Started>(
        request.entity,
        &request.target,
        "container.start",
        Some(Mutation {
            starting: true,
            stopping: false,
        }),
    ) else {
        return;
    };
    let request = Start {
        entity: request.entity,
        target: request.target.clone(),
        ownership: request.ownership,
    };
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let result = Admission::execute_start(&request, &helper, &owner);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}

fn stop(trigger: On<Stop>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) = admission.accept::<Stopped>(
        request.entity,
        &request.target,
        "container.stop",
        Some(Mutation {
            starting: false,
            stopping: true,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let client = EngineClient::new(settings);
            let result = client.stop().map(|()| Stopped(client.status()));
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}

fn inspect(trigger: On<Inspect>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) =
        admission.accept::<StatusRead>(request.entity, &request.target, "container.status", None)
    else {
        return;
    };
    let settings = request.target.settings.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let result = Ok(StatusRead(EngineClient::new(settings).status()));
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}

fn logs(trigger: On<ReadLogs>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) =
        admission.accept::<LogText>(request.entity, &request.target, "container.logs", None)
    else {
        return;
    };
    let settings = request.target.settings.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let result = Host::read_engine_logs(&settings).map(LogText);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}

fn configure(trigger: On<Configure>, mut admission: Admission) {
    let request = trigger.event();
    let Some((entity, _, _, wake)) = admission.accept::<Configured>(
        request.entity,
        &request.target,
        "container.configure",
        Some(Mutation {
            starting: false,
            stopping: false,
        }),
    ) else {
        return;
    };
    let settings = request.target.settings.clone();
    admission
        .commands
        .entity(entity)
        .insert(ControlTask(IoTaskPool::get().spawn(async move {
            let result = EngineClient::new(settings).configure().map(Configured);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        })));
}
