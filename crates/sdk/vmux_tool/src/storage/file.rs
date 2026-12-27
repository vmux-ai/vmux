use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::path::PathBuf;
use vmux_ecs::{IoTask, TaskError};

pub(super) struct FileReadPlugin;

impl Plugin for FileReadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, read);
    }
}

#[derive(Component)]
pub struct PendingFileRead(pub PathBuf);

#[derive(Component)]
pub struct FileReadOutcome(pub Result<String, String>);

#[derive(Component)]
pub(super) struct FileBytes(pub(super) String);

fn read(
    requests: Query<
        (
            Entity,
            &PendingFileRead,
            Option<&FileBytes>,
            Option<&TaskError<FileBytes>>,
        ),
        Without<IoTask<FileBytes>>,
    >,
    mut commands: Commands,
) {
    for (entity, request, bytes, error) in &requests {
        if let Some(bytes) = bytes {
            commands
                .entity(entity)
                .insert(FileReadOutcome(Ok(bytes.0.clone())))
                .remove::<(PendingFileRead, FileBytes)>();
        } else if let Some(error) = error {
            commands
                .entity(entity)
                .insert(FileReadOutcome(Err(error.to_string())))
                .remove::<(PendingFileRead, TaskError<FileBytes>)>();
        } else {
            let path = request.0.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                super::LocalFs(&path)
                    .read_bounded_regular_to_string(super::LocalFs::MAX_CONFIG_READ_BYTES)
                    .map(FileBytes)
                    .map_err(|error| error.to_string())
            }));
        }
    }
}
