use std::any::TypeId;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::Revision;
use vmux_ecs::time::{Clock, Deadline};
use vmux_vm::{Settings, SettingsPaths};

use crate::control::{Changed, Configured, Finished, LogText, Started, StatusRead, Stopped};

use super::lifecycle::InspectPollDeadline;
use super::{
    ConfigurationRevision, EngineView, InspectTask, LastError, Logs, NextInspection, Observed,
    PageView,
};

pub(super) struct HostCompletionPlugin;

impl Plugin for HostCompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(acknowledge::<Started>)
            .add_observer(started)
            .add_observer(acknowledge::<Stopped>)
            .add_observer(stopped)
            .add_observer(acknowledge::<StatusRead>)
            .add_observer(inspected)
            .add_observer(acknowledge::<LogText>)
            .add_observer(logged)
            .add_observer(acknowledge::<Configured>)
            .add_observer(configured)
            .add_observer(acknowledge::<Changed>)
            .add_observer(changed);
    }
}

fn acknowledge<R: Send + Sync + 'static>(
    trigger: On<Finished<R>>,
    mut engines: Query<(&mut LastError, &mut Revision), With<EngineView>>,
    mut pages: Query<(&mut Revision, &mut LastError), (With<PageView>, Without<EngineView>)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((mut error, mut revision)) = engines.get_mut(event.entity) else {
        return;
    };
    if event.mutates {
        revision.0 = revision.0.saturating_add(1);
    }
    if let Err(value) = &event.result {
        error.message = value.clone();
        error.completion = Some(TypeId::of::<R>());
    }
    if let Ok((mut completed, mut page_error)) = pages.get_mut(event.requester) {
        if event.mutates {
            completed.0 = completed.0.wrapping_add(1);
        }
        match &event.result {
            Ok(_) => {
                page_error.message.clear();
                page_error.completion = None;
            }
            Err(message) => {
                page_error.message = message.clone();
                page_error.completion = Some(TypeId::of::<R>());
            }
        }
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    commands
        .entity(event.entity)
        .remove::<(InspectTask, Deadline<InspectPollDeadline>)>()
        .insert(NextInspection(now));
}

fn started(
    trigger: On<Finished<Started>>,
    mut engines: Query<(&mut Observed, &mut LastError), With<EngineView>>,
) {
    let event = trigger.event();
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, mut error)) = engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    error.message.clear();
    error.completion = None;
}

fn stopped(
    trigger: On<Finished<Stopped>>,
    mut engines: Query<(&mut Observed, &mut LastError), With<EngineView>>,
) {
    let event = trigger.event();
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, mut error)) = engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    error.message.clear();
    error.completion = None;
}

fn inspected(
    trigger: On<Finished<StatusRead>>,
    mut engines: Query<(&mut Observed, &mut LastError), With<EngineView>>,
) {
    let event = trigger.event();
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, mut error)) = engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    error.message.clear();
    error.completion = None;
}

fn logged(
    trigger: On<Finished<LogText>>,
    mut engines: Query<(&mut Logs, &mut LastError), With<EngineView>>,
) {
    let event = trigger.event();
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut logs, mut error)) = engines.get_mut(event.entity) else {
        return;
    };
    logs.0 = value.0.clone();
    if error.completion == Some(TypeId::of::<LogText>()) {
        error.message.clear();
        error.completion = None;
    }
}

fn configured(
    trigger: On<Finished<Configured>>,
    mut engines: Query<
        (
            &mut Observed,
            &mut LastError,
            &mut Settings,
            &mut ConfigurationRevision,
        ),
        With<EngineView>,
    >,
) {
    let event = trigger.event();
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, mut error, mut settings, mut revision)) = engines.get_mut(event.entity)
    else {
        return;
    };
    *settings = value.0.clone();
    revision.0 += 1;
    let paths = SettingsPaths::from(&*settings);
    observed.0.socket = paths.socket;
    observed.0.log = paths.log;
    error.message.clear();
    error.completion = None;
}

fn changed(trigger: On<Finished<Changed>>, mut engines: Query<&mut LastError, With<EngineView>>) {
    let event = trigger.event();
    let Ok(_) = &event.result else {
        return;
    };
    let Ok(mut error) = engines.get_mut(event.entity) else {
        return;
    };
    error.message.clear();
    error.completion = None;
}
