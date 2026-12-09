use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{JobWake, KeyboardOwner, Revision};
use vmux_vm::{EngineClient, Settings};

use crate::control::{Busy, Ownership, Start, Target};

use super::{
    ContainerSet, EngineView, InspectTask, Inspected, NextInspection, Observed, Opened, PageView,
};

pub(super) struct InspectPollDeadline;

pub(super) struct EngineLifecyclePlugin;

impl Plugin for EngineLifecyclePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<InspectPollDeadline>::default())
            .add_systems(
                Update,
                (inspect, autostart).chain().in_set(ContainerSet::Inspect),
            );
    }
}

type InspectedEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static mut Observed,
        &'static mut NextInspection,
        &'static Revision,
        Option<&'static mut InspectTask>,
    ),
    With<EngineView>,
>;

fn inspect(
    mut engines: InspectedEngines,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, settings, mut observed, mut next, revision, task) in &mut engines {
        if let Some(mut task) = task {
            let Poll::Ready(status) = Future::poll(Pin::new(&mut task.task), &mut context) else {
                continue;
            };
            if *settings == task.settings && *revision == task.revision {
                observed.0 = status;
                commands.entity(entity).insert(Inspected);
            }
            commands.entity(entity).remove::<InspectTask>();
            let due = now + Duration::from_secs(1);
            next.0 = due;
            if clock.is_some() {
                commands
                    .entity(entity)
                    .insert(Deadline::<InspectPollDeadline>::at(due));
            }
            continue;
        }
        if now < next.0 {
            continue;
        }
        let settings = settings.clone();
        let requested = settings.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        commands.entity(entity).insert(InspectTask {
            settings: requested,
            revision: *revision,
            task: IoTaskPool::get().spawn(async move {
                let status = EngineClient::new(settings).status();
                if let Some(wake) = wake {
                    wake.wake();
                }
                status
            }),
        });
    }
}

type UnopenedEngines<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Settings,
        &'static Observed,
        Option<&'static Busy>,
    ),
    (With<EngineView>, With<Inspected>, Without<Opened>),
>;

fn autostart(
    pages: Query<Entity, (With<PageView>, With<KeyboardOwner>)>,
    engines: UnopenedEngines,
    mut commands: Commands,
) {
    if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return;
    }
    let Some(page) = pages.iter().next() else {
        return;
    };
    for (entity, settings, observed, busy) in &engines {
        commands.entity(entity).insert(Opened);
        if observed.0.running || observed.0.docker_ready || busy.is_some() {
            continue;
        }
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
}
