use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, Operation};
use vmux_job::{JobOwner, JobOwnership, JobPlugin, JobRequest, JobResult, JobSet};

use crate::{
    Location, ReadCompleted, ReadRequest, Root, Set, WriteCompleted, WriteFailure, WriteRequest,
};

use read::ReadJob;
use write::WriteJob;

mod db;
mod read;
mod write;

pub struct LocalPlugin;

impl bevy_app::Plugin for LocalPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<ReadJob>::default(),
            JobPlugin::<WriteJob>::default(),
        ))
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
                receive_read
                    .pipe(emit_read_completed)
                    .run_if(any_with_component::<JobResult<ReadJob>>),
                receive_write
                    .pipe(emit_write_completed)
                    .run_if(any_with_component::<JobResult<WriteJob>>),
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
        commands.entity(request.entity).insert(JobRequest(ReadJob {
            data: location.0.clone(),
        }));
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
        commands.entity(request.entity).insert(JobRequest(WriteJob {
            data: location.0.clone(),
            request: request.clone(),
        }));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive_read(mut results: Results<ReadJob>, mut commands: Commands) -> Vec<ReadCompleted> {
    let mut completed = Vec::new();
    for (entity, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("read result consumed".into()));
        let value = match value {
            Ok(value) => value,
            Err(error) => Err(error),
        };
        completed.push(ReadCompleted {
            entity,
            result: Some(value),
        });
        commands
            .entity(entity)
            .remove::<JobResult<ReadJob>>()
            .remove::<JobRequest<ReadJob>>();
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

fn receive_write(mut results: Results<WriteJob>, mut commands: Commands) -> Vec<WriteCompleted> {
    let mut completed = Vec::new();
    for (entity, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("write result consumed".into()));
        let value = match value {
            Ok(value) => value,
            Err(error) => Err(WriteFailure::Storage(error)),
        };
        completed.push(WriteCompleted {
            entity,
            result: Some(value),
        });
        commands
            .entity(entity)
            .remove::<JobResult<WriteJob>>()
            .remove::<JobRequest<WriteJob>>();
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

type Results<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<J>,
        &'static JobOwner<J>,
        Option<&'static ChildOf>,
    ),
>;
