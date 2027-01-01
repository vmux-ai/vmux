use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Revision;
use vmux_vm::Settings;

use crate::control::{Busy, Configure, Ownership, ReadLogs, Start, Stop, Target};
use crate::{ConfigureEngineRequest, ReadEngineLogsRequest, StartEngineRequest, StopEngineRequest};

use super::{EngineView, LastError, Observed, Session};

pub(super) struct HostInputPlugin;

impl Plugin for HostInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_session)
            .add_systems(Update, (start, configure, stop, logs));
    }
}

fn attach_session(
    trigger: On<Add<Session>>,
    sessions: Query<(Option<&Revision>, Option<&LastError>), With<Session>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((revision, error)) = sessions.get(entity) else {
        return;
    };
    if revision.is_none() {
        commands.entity(entity).try_insert(Revision::default());
    }
    if error.is_none() {
        commands.entity(entity).try_insert(LastError::default());
    }
}

fn start(
    mut requests: PopulatedMessageReader<StartEngineRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed, Option<&Busy>), With<EngineView>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, _, _)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) {
            continue;
        }
        commands.trigger(Start {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
            ownership: Ownership::Application,
        });
    }
}

fn configure(
    mut requests: PopulatedMessageReader<ConfigureEngineRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings, &Observed, Option<&Busy>), With<EngineView>>,
    mut commands: Commands,
) {
    let Ok((entity, settings, observed, busy)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) {
            continue;
        }
        if busy.is_some() || observed.0.running {
            continue;
        }
        let mut requested = settings.clone();
        requested.shared_directory = PathBuf::from(&request.shared_directory);
        requested.cpus = request.cpus;
        requested.memory_mib = request.memory_mib;
        commands.trigger(Configure {
            entity,
            target: Target {
                reply: entity,
                settings: requested,
                requester: request.target,
            },
        });
    }
}

fn stop(
    mut requests: PopulatedMessageReader<StopEngineRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let Ok((entity, settings)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) {
            continue;
        }
        commands.trigger(Stop {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
        });
    }
}

fn logs(
    mut requests: PopulatedMessageReader<ReadEngineLogsRequest>,
    pages: Query<(), With<Session>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let Ok((entity, settings)) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    for request in requests.read() {
        if !pages.contains(request.target) {
            continue;
        }
        commands.trigger(ReadLogs {
            entity,
            target: Target {
                reply: entity,
                settings: settings.clone(),
                requester: request.target,
            },
        });
    }
}
