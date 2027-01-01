use std::io;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{CascadeRemovePlugin, JobWake, TaskPoll};
use vmux_vm::{ContainerLogs, DockerClient, Settings};

use crate::InspectRequest;
use crate::host::{EngineView, Observed, Session};

use super::{EntryRow, InventorySet, Output, Record};

struct LogPollDeadline;

pub(super) struct ContainerLogsPlugin;

impl Plugin for ContainerLogsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(
            (
                DeadlinePlugin::<LogPollDeadline>::default(),
                CascadeRemovePlugin::<
                    Session,
                    (Selection, Output, LogTask, Deadline<LogPollDeadline>),
                >::default(),
            ),
        )
        .add_systems(
            Update,
            (select, begin, poll).chain().in_set(InventorySet::Logs),
        );
    }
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
    mut requests: PopulatedMessageReader<InspectRequest>,
    pages: Query<Option<&Output>, With<Session>>,
    engines: Query<Entity, With<EngineView>>,
    entries: Query<EntryRow, With<Record>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let Ok(engine) = engines.single() else {
        let _ = requests.read().count();
        return;
    };
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for request in requests.read() {
        let Ok(previous) = pages.get(request.target) else {
            continue;
        };
        if !request.id.is_empty()
            && !entries
                .iter()
                .any(|row| row.parent.parent() == engine && row.id.0 == request.id)
        {
            continue;
        }
        commands
            .entity(request.target)
            .remove::<Deadline<LogPollDeadline>>()
            .insert(Selection {
                id: request.id.clone(),
                logs: request.logs,
                next: now,
            });
        if previous.is_none_or(|output| output.id != request.id) {
            commands.entity(request.target).insert(Output {
                id: request.id.clone(),
                ..Default::default()
            });
        }
    }
}

fn begin(
    pages: Query<(Entity, &Selection, Option<&LogTask>), With<Session>>,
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
        .map_or_else(Instant::now, |clock| clock.now());
    for (page, selection, task) in &pages {
        if !selection.logs || selection.id.is_empty() || task.is_some() || now < selection.next {
            continue;
        }
        let socket = vmux_vm::SettingsPaths::from(settings).socket;
        let id = selection.id.clone();
        let request_id = id.clone();
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        commands.entity(page).insert(LogTask {
            id,
            task: IoTaskPool::get().spawn(async move {
                let docker = DockerClient::from(socket.as_path());
                let result =
                    ContainerLogs::try_from((&docker, request_id.as_str())).map(|out| out.0);
                if let Some(wake) = wake {
                    wake.wake();
                }
                result
            }),
        });
    }
}

fn poll(
    mut pages: Query<(Entity, &mut Selection, &mut Output, &mut LogTask), With<Session>>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let poll = TaskPoll(wake.as_deref());
    for (page, mut selection, mut output, mut task) in &mut pages {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(page).remove::<LogTask>();
        if selection.id != task.id {
            selection.next = now;
            commands.entity(page).remove::<Deadline<LogPollDeadline>>();
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let due = now + Duration::from_secs(2);
        selection.next = due;
        if clock.is_some() {
            commands
                .entity(page)
                .insert(Deadline::<LogPollDeadline>::from(due));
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
