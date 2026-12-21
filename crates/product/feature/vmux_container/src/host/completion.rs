use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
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
    clock: Option<Res<'w, vmux_ecs::time::Clock>>,
    commands: Commands<'w, 's>,
}

impl Completion<'_, '_> {
    fn clear_error(error: &mut LastError) {
        error.message.clear();
        error.completion = None;
    }

    fn fail_error<R: 'static>(error: &mut LastError, message: &str) {
        error.message = message.into();
        error.completion = Some(std::any::TypeId::of::<R>());
    }

    fn resolve_error<R: 'static>(error: &mut LastError) {
        if error.completion == Some(std::any::TypeId::of::<R>()) {
            Self::clear_error(error);
        }
    }

    fn acknowledge<R: Send + Sync + 'static>(&mut self, event: &Finished<R>) -> bool {
        let Ok((_, _, mut error, _, _, mut revision)) = self.engines.get_mut(event.entity) else {
            return false;
        };
        if event.mutates {
            *revision = revision.saturating_next();
        }
        if let Err(value) = &event.result {
            Self::fail_error::<R>(&mut error, value);
        }
        if let Ok((mut completed, mut page_error)) = self.pages.get_mut(event.requester) {
            if event.mutates {
                completed.0 = completed.0.wrapping_add(1);
            }
            match &event.result {
                Ok(_) => Self::clear_error(&mut page_error),
                Err(error) => Self::fail_error::<R>(&mut page_error, error),
            }
        }
        let now = self
            .clock
            .as_deref()
            .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
        self.commands
            .entity(event.entity)
            .remove::<(
                InspectTask,
                vmux_ecs::time::Deadline<super::lifecycle::InspectPollDeadline>,
            )>()
            .insert(NextInspection(now));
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
    let Ok((mut observed, _, mut error, _, _, _)) = completion.engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    Completion::clear_error(&mut error);
}

fn stopped(trigger: On<Finished<Stopped>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, _, mut error, _, _, _)) = completion.engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    Completion::clear_error(&mut error);
}

fn inspected(trigger: On<Finished<StatusRead>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, _, mut error, _, _, _)) = completion.engines.get_mut(event.entity) else {
        return;
    };
    observed.0 = value.0.clone();
    Completion::clear_error(&mut error);
}

fn logged(trigger: On<Finished<LogText>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((_, mut logs, mut error, _, _, _)) = completion.engines.get_mut(event.entity) else {
        return;
    };
    logs.0 = value.0.clone();
    Completion::resolve_error::<LogText>(&mut error);
}

fn configured(trigger: On<Finished<Configured>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(value) = &event.result else {
        return;
    };
    let Ok((mut observed, _, mut error, mut settings, mut revision, _)) =
        completion.engines.get_mut(event.entity)
    else {
        return;
    };
    *settings = value.0.clone();
    revision.0 += 1;
    let paths = vmux_vm::SettingsPaths::from(&*settings);
    observed.0.socket = paths.socket;
    observed.0.log = paths.log;
    Completion::clear_error(&mut error);
}

fn changed(trigger: On<Finished<Changed>>, mut completion: Completion) {
    let event = trigger.event();
    if !completion.acknowledge(event) {
        return;
    }
    let Ok(_) = &event.result else {
        return;
    };
    let Ok((_, _, mut error, _, _, _)) = completion.engines.get_mut(event.entity) else {
        return;
    };
    Completion::clear_error(&mut error);
}
