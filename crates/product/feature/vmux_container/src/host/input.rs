use std::path::PathBuf;

use bevy::prelude::*;
use bevy_cef::prelude::UiInput;
use vmux_ecs::page::PageReady;
use vmux_ecs::{PageMetadata, Revision};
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
    trigger: On<UiInput<PageReady>>,
    pages: Query<(&PageMetadata, Option<&Revision>)>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok((page, revision)) = pages.get(entity) else {
        return;
    };
    if !vmux_api::RoutePattern::new(ContainerPlugin::url(), false).matches(&page.url)
        && !vmux_api::RoutePattern::new(crate::Docker::url(), false).matches(&page.url)
        && !vmux_api::RoutePattern::new(crate::Containers::url(), true).matches(&page.url)
    {
        commands
            .entity(entity)
            .remove::<(PageView, vmux_ecs::address::AddressScope)>();
        return;
    }
    commands.entity(entity).insert((
        PageView,
        vmux_ecs::address::AddressScope::subtree(ContainerPlugin::url()),
    ));
    if revision.is_none() {
        commands
            .entity(entity)
            .insert((Revision::default(), LastError::default()));
    }
}

type ConfiguredEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static Observed,
        Option<&'static Busy>,
    ),
    With<EngineView>,
>;

fn start(
    trigger: On<UiInput<ContainerStartRequest>>,
    pages: Query<(), With<PageView>>,
    engines: ConfiguredEngines,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.webview) {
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
            requester: event.webview,
        },
        ownership: Ownership::Application,
    });
}

fn configure(
    trigger: On<UiInput<ContainerSettingsRequest>>,
    pages: Query<(), With<PageView>>,
    engines: ConfiguredEngines,
    mut commands: Commands,
) {
    let event = trigger.event();
    if !pages.contains(event.webview) {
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
            requester: event.webview,
        },
    });
}

fn stop(
    trigger: On<UiInput<ContainerStopRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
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
    trigger: On<UiInput<ContainerLogsRequest>>,
    pages: Query<(), With<PageView>>,
    engines: Query<(Entity, &Settings), With<EngineView>>,
    mut commands: Commands,
) {
    let page = trigger.event().webview;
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
