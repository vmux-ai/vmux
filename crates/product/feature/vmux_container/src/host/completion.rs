use std::time::Instant;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::Revision;
use vmux_vm::Settings;

use crate::control::{Changed, Configured, Finished, LogText, Started, StatusRead, Stopped};

use super::{
    ConfigurationRevision, EngineView, InspectTask, LastError, Logs, NextInspection, Observed,
    PageView,
};

pub(super) struct HostCompletionPlugin;

impl Plugin for HostCompletionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(started)
            .add_observer(stopped)
            .add_observer(inspected)
            .add_observer(logged)
            .add_observer(configured)
            .add_observer(changed);
    }
}

type CompletedEngines<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Observed,
        &'static mut Logs,
        &'static mut LastError,
        &'static mut Settings,
        &'static mut ConfigurationRevision,
        &'static mut Revision,
    ),
    With<EngineView>,
>;

type CompletedPages<'w, 's> = Query<
    'w,
    's,
    (&'static mut Revision, &'static mut LastError),
    (With<PageView>, Without<EngineView>),
>;

#[derive(SystemParam)]
struct Completion<'w, 's> {
    engines: CompletedEngines<'w, 's>,
    pages: CompletedPages<'w, 's>,
    commands: Commands<'w, 's>,
}

impl Completion<'_, '_> {
    fn acknowledge<R: Send + Sync + 'static>(&mut self, event: &Finished<R>) -> bool {
        let Ok((_, _, mut error, _, _, mut revision)) = self.engines.get_mut(event.entity) else {
            return false;
        };
        if event.mutates {
            *revision = revision.saturating_next();
        }
        if let Err(value) = &event.result {
            super::fail_last_error::<R>(&mut error, value);
        }
        if let Ok((mut completed, mut page_error)) = self.pages.get_mut(event.requester) {
            if event.mutates {
                completed.0 = completed.0.wrapping_add(1);
            }
            match &event.result {
                Ok(_) => super::clear_last_error(&mut page_error),
                Err(error) => super::fail_last_error::<R>(&mut page_error, error),
            }
        }
        self.commands
            .entity(event.entity)
            .remove::<InspectTask>()
            .insert(NextInspection(Instant::now()));
        true
    }
}

fn started(trigger: On<Finished<Started>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let (mut observed, _, mut error, _, _, _) = completion.engines.get_mut(event.entity).unwrap();
    observed.0 = value.0.clone();
    super::clear_last_error(&mut error);
}

fn stopped(trigger: On<Finished<Stopped>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let (mut observed, _, mut error, _, _, _) = completion.engines.get_mut(event.entity).unwrap();
    observed.0 = value.0.clone();
    super::clear_last_error(&mut error);
}

fn inspected(trigger: On<Finished<StatusRead>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let (mut observed, _, mut error, _, _, _) = completion.engines.get_mut(event.entity).unwrap();
    observed.0 = value.0.clone();
    super::clear_last_error(&mut error);
}

fn logged(trigger: On<Finished<LogText>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let (_, mut logs, mut error, _, _, _) = completion.engines.get_mut(event.entity).unwrap();
    logs.0 = value.0.clone();
    super::resolve_last_error::<LogText>(&mut error);
}

fn configured(trigger: On<Finished<Configured>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let (mut observed, _, mut error, mut settings, mut revision, _) =
        completion.engines.get_mut(event.entity).unwrap();
    *settings = value.0.clone();
    revision.0 += 1;
    observed.0.socket = settings.socket();
    observed.0.log = settings.log();
    super::clear_last_error(&mut error);
}

fn changed(trigger: On<Finished<Changed>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(_) = &event.result else {
        return;
    };
    let (_, _, mut error, _, _, _) = completion.engines.get_mut(event.entity).unwrap();
    super::clear_last_error(&mut error);
}
