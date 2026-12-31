use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::address::AddressScope;
use vmux_ecs::{PageMetadata, Revision, UiEvent, UiPageReady};
use vmux_vm::Settings;

use crate::ContainerPlugin;
use crate::control::{Busy, Configure, Ownership, ReadLogs, Start, Stop, Target};
use crate::event::{
    ContainerLogsRequest, ContainerSettingsRequest, ContainerStartRequest, ContainerStopRequest,
};

use super::{EngineView, LastError, Observed, PageView};

pub(super) struct HostInputPlugin;

impl Plugin for HostInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(page_ready)
            .add_observer(start)
            .add_observer(configure)
            .add_observer(stop)
            .add_observer(logs);
    }
}

fn page_ready(
    trigger: On<UiPageReady>,
    pages: Query<(&PageMetadata, Option<&Revision>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().page;
    let Ok((page, revision)) = pages.get(entity) else {
        return;
    };
    if !bool::from(vmux_api::RouteMatch(
        vmux_api::RoutePattern::from((ContainerPlugin::url(), false)),
        &page.url,
    )) && !bool::from(vmux_api::RouteMatch(
        vmux_api::RoutePattern::from((crate::Docker::url(), false)),
        &page.url,
    )) && !bool::from(vmux_api::RouteMatch(
        vmux_api::RoutePattern::from((crate::Containers::url(), true)),
        &page.url,
    )) {
        commands.entity(entity).remove::<(PageView, AddressScope)>();
        return;
    }
    commands
        .entity(entity)
        .insert((PageView, AddressScope::from(ContainerPlugin::url())));
    if revision.is_none() {
        commands
            .entity(entity)
            .insert((Revision::default(), LastError::default()));
    }
}

fn start(
    trigger: On<UiEvent<ContainerStartRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed, Option<&Busy>), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    if !pages.contains(page) {
        return;
    }
    let Ok((entity, settings, _, _)) = engines.single() else {
        return;
    };
    commands.trigger(Start {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: page,
        },
        ownership: Ownership::Application,
    });
}

fn configure(
    trigger: On<UiEvent<ContainerSettingsRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings, &Observed, Option<&Busy>), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    let event = trigger.event();
    if !pages.contains(page) {
        return;
    }
    let Ok((entity, settings, observed, busy)) = engines.single() else {
        return;
    };
    if busy.is_some() || observed.0.running {
        return;
    }
    let mut requested = settings.clone();
    requested.shared_directory = PathBuf::from(&event.payload.shared_directory);
    requested.cpus = event.payload.cpus;
    requested.memory_mib = event.payload.memory_mib;
    commands.trigger(Configure {
        entity,
        target: Target {
            reply: entity,
            settings: requested,
            requester: page,
        },
    });
}

fn stop(
    trigger: On<UiEvent<ContainerStopRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    if !pages.contains(page) {
        return;
    }
    let Ok((entity, settings)) = engines.single() else {
        return;
    };
    commands.trigger(Stop {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: page,
        },
    });
}

fn logs(
    trigger: On<UiEvent<ContainerLogsRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    if !pages.contains(page) {
        return;
    }
    let Ok((entity, settings)) = engines.single() else {
        return;
    };
    commands.trigger(ReadLogs {
        entity,
        target: Target {
            reply: entity,
            settings: settings.clone(),
            requester: page,
        },
    });
}
