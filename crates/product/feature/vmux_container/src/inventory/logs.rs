use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task};
use bevy_cef::prelude::UiInput;
use vmux_ecs::JobWake;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_vm::{DockerClient, Settings};

use crate::event::ContainerInspectRequest;
use crate::host::{EngineView, Observed, PageView};

use super::{Catalog, InventorySet, Output};

struct LogPollDeadline;

pub(super) struct ContainerLogsPlugin;

impl Plugin for ContainerLogsPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<LogPollDeadline>::default())
            .add_observer(select)
            .add_observer(clear_on_leave)
            .add_systems(Update, (begin, poll).chain().in_set(InventorySet::Logs));
    }
}

fn clear_on_leave(trigger: On<Remove<PageView>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<(Selection, Output, LogTask, Deadline<LogPollDeadline>)>();
}

#[derive(Component)]
struct Selection {
    id: String,
    logs: bool,
    next: Instant,
}

#[derive(Component)]
struct LogTask {
    id: String,
    task: Task<io::Result<String>>,
}

fn select(
    trigger: On<UiInput<ContainerInspectRequest>>,
    pages: Query<Option<&Output>, With<PageView>>,
    engines: Query<Entity, With<EngineView>>,
    catalog: Catalog,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok(previous) = pages.get(event.webview) else {
        return;
    };
    let Ok(engine) = engines.single() else {
        return;
    };
    if !event.payload.id.is_empty() && !catalog.contains(engine, &event.payload.id) {
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    commands
        .entity(event.webview)
        .remove::<Deadline<LogPollDeadline>>()
        .insert(Selection {
            id: event.payload.id.clone(),
            logs: event.payload.logs,
            next: now,
        });
    if previous.is_none_or(|output| output.id != event.payload.id) {
        commands.entity(event.webview).insert(Output {
            id: event.payload.id.clone(),
            ..Default::default()
        });
    }
}

type LogPages<'w, 's> =
    Query<'w, 's, (Entity, &'static Selection, Option<&'static LogTask>), With<PageView>>;

fn begin(
    pages: LogPages,
    engines: Query<(&Settings, &Observed), With<EngineView>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((settings, observed)) = engines.single() else {
        return;
    };
    if !observed.0.docker_ready {
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (page, selection, task) in &pages {
        if !selection.logs || selection.id.is_empty() || task.is_some() || now < selection.next {
            continue;
        }
        let socket = vmux_vm::SettingsPaths(settings).socket();
        let id = selection.id.clone();
        let request_id = id.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        commands.entity(page).insert(LogTask {
            id,
            task: IoTaskPool::get().spawn(async move {
                let result = DockerClient::new(&socket).logs(&request_id);
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
}

fn poll(
    mut pages: Query<(Entity, &mut Selection, &mut Output, &mut LogTask), With<PageView>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (page, mut selection, mut output, mut task) in &mut pages {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.task), &mut context) else {
            continue;
        };
        commands.entity(page).remove::<LogTask>();
        if selection.id != task.id {
            selection.next = now;
            commands.entity(page).remove::<Deadline<LogPollDeadline>>();
            vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            continue;
        }
        let due = now + Duration::from_secs(2);
        selection.next = due;
        if clock.is_some() {
            commands
                .entity(page)
                .insert(Deadline::<LogPollDeadline>::at(due));
        }
        output.ready = true;
        match result {
            Ok(text) => {
                output.text = text;
                output.error.clear();
            }
            Err(error) => {
                output.error = error.to_string();
            }
        }
    }
}
