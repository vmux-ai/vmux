use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation};
use vmux_job::{BlockingTaskFailed, JobSet};

use crate::{
    Location, ReadCompleted, ReadRequest, Root, Set, WriteCompleted, WriteFailure, WriteRequest,
};

use read::{LocalReadPlugin, ReadJob, ReadOutcome, ReadOwner};
use write::{LocalWritePlugin, WriteJob, WriteOutcome, WriteOwner};

mod db;
mod read;
mod write;

pub struct LocalPlugin;

impl bevy_app::Plugin for LocalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((LocalReadPlugin, LocalWritePlugin))
            .add_systems(
                Update,
                (
                    read.run_if(on_message::<ReadRequest>),
                    write.run_if(on_message::<WriteRequest>),
                )
                    .in_set(Set::Dispatch),
            )
            .add_systems(
                Update,
                (
                    receive_read.pipe(emit_read_completed).run_if(
                        any_with_component::<ReadOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<ReadOutcome>>),
                    ),
                    receive_write.pipe(emit_write_completed).run_if(
                        any_with_component::<WriteOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<WriteOutcome>>),
                    ),
                )
                    .in_set(JobSet::Apply),
            );
    }
}

fn read(
    mut requests: MessageReader<ReadRequest>,
    locations: Query<&Location, With<Root>>,
    active: Query<&ChildOf, With<Operation>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(parent) = active.get(request.entity) else {
            continue;
        };
        if parent.parent() != request.root {
            continue;
        }
        let Ok(location) = locations.get(request.root) else {
            continue;
        };
        commands.entity(request.entity).insert(ReadJob {
            data: location.0.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn write(
    mut requests: MessageReader<WriteRequest>,
    locations: Query<&Location, With<Root>>,
    active: Query<&ChildOf, With<Operation>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
    #[cfg(feature = "profile-sync")] sync_context: crate::sync_runtime::Context,
    #[cfg(feature = "profile-sync")] mut replies: MessageWriter<WriteCompleted>,
) {
    for request in requests.read() {
        let Ok(parent) = active.get(request.entity) else {
            continue;
        };
        if parent.parent() != request.root {
            continue;
        }
        #[cfg(feature = "profile-sync")]
        if request
            .scope
            .as_ref()
            .is_some_and(|scope| !sync_context.accepts_scope(request.root, scope))
        {
            replies.write(WriteCompleted {
                entity: request.entity,
                result: Some(Err(WriteFailure::Conflict)),
            });
            continue;
        }
        let Ok(location) = locations.get(request.root) else {
            continue;
        };
        commands.entity(request.entity).insert(WriteJob {
            data: location.0.clone(),
            request: request.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type ReadResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut ReadOutcome>,
        Option<&'static BlockingTaskFailed<ReadOutcome>>,
        &'static ReadOwner,
        Option<&'static ChildOf>,
    ),
    Or<(With<ReadOutcome>, With<BlockingTaskFailed<ReadOutcome>>)>,
>;

type WriteResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut WriteOutcome>,
        Option<&'static BlockingTaskFailed<WriteOutcome>>,
        &'static WriteOwner,
        Option<&'static ChildOf>,
    ),
    Or<(With<WriteOutcome>, With<BlockingTaskFailed<WriteOutcome>>)>,
>;

fn receive_read(mut results: ReadResults, mut commands: Commands) -> Vec<ReadCompleted> {
    let mut completed = Vec::new();
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            ReadOutcome,
            BlockingTaskFailed<ReadOutcome>,
            ReadOwner,
            ReadJob,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("read result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        completed.push(ReadCompleted {
            entity,
            result: Some(value),
        });
    }
    completed
}

fn emit_read_completed(
    In(completed): In<Vec<ReadCompleted>>,
    mut replies: MessageWriter<ReadCompleted>,
) {
    for reply in completed {
        replies.write(reply);
    }
}

fn receive_write(mut results: WriteResults, mut commands: Commands) -> Vec<WriteCompleted> {
    let mut completed = Vec::new();
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            WriteOutcome,
            BlockingTaskFailed<WriteOutcome>,
            WriteOwner,
            WriteJob,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err(WriteFailure::Storage("write result consumed".into()))),
            (None, Some(failed)) => Err(WriteFailure::Storage(failed.error.to_string())),
            (None, None) => continue,
        };
        completed.push(WriteCompleted {
            entity,
            result: Some(value),
        });
    }
    completed
}

fn emit_write_completed(
    In(completed): In<Vec<WriteCompleted>>,
    mut replies: MessageWriter<WriteCompleted>,
) {
    for reply in completed {
        replies.write(reply);
    }
}
