use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, futures_lite::future};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{JobWake, KeyboardOwner, Revision};
use vmux_vm::{EngineClient, Settings};

use crate::control::{Busy, Ownership, Start, Target};

use super::{
    ContainerSet, EngineView, InspectTask, Inspected, NextInspection, Observed, Opened, PageView,
};

struct InspectPollDeadline;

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
    for (entity, settings, mut observed, mut next, revision, task) in &mut engines {
        if let Some(mut task) = task {
            let Some(status) = future::block_on(future::poll_once(&mut task.task)) else {
                continue;
            };
            if *settings == task.settings && *revision == task.revision {
                observed.0 = status;
                commands.entity(entity).insert(Inspected);
            }
            commands.entity(entity).remove::<InspectTask>();
            next.0 = Instant::now() + Duration::from_secs(1);
            if let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<InspectPollDeadline>::after(
                        clock,
                        Duration::from_secs(1),
                    ));
            }
            continue;
        }
        if Instant::now() < next.0 {
            continue;
        }
        let settings = settings.clone();
        let requested = settings.clone();
        let wake = JobWake::optional_waker(wake.as_deref());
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
