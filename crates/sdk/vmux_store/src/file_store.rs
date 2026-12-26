use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_task::{IoTaskPlugin, IoTaskSet};

pub(crate) use types::{ActiveStorePaths, CanonicalStorePath, InFlightStoreIo};
pub use types::{
    FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
    FileStoreError, FileStoreSet, StoreScope, StoreTicket, StoreTicketClock,
};
use types::{LoadedSnapshot, QueueOrder, SavedSnapshot};

mod queue;
#[cfg(test)]
mod tests;
mod types;

#[vmux_macro::phantom_default]
pub struct FileStorePlugin<S: FileStoreCodec>(PhantomData<fn() -> S>);

impl<S: FileStoreCodec> Plugin for FileStorePlugin<S> {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query::<&ActiveStorePaths>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Active store paths"), ActiveStorePaths::default()));
            app.add_observer(release_active_path);
        }
        if app
            .world_mut()
            .query::<&QueueOrder<S>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new(format!("File store queue {}", std::any::type_name::<S>())),
                QueueOrder::<S>::default(),
            ));
        }
        app.init_resource::<StoreTicketClock>()
            .add_message::<FileLoadRequest<S>>()
            .add_message::<FileLoadResult<S>>()
            .add_message::<FileSaveRequest<S>>()
            .add_message::<FileSaveResult<S>>()
            .add_plugins((
                IoTaskPlugin::<LoadedSnapshot<S>>::default(),
                IoTaskPlugin::<SavedSnapshot<S>>::default(),
                queue::FileStoreQueuePlugin::<S>::default(),
            ))
            .configure_sets(
                Update,
                (
                    FileStoreSet::Collect,
                    FileStoreSet::Admit,
                    FileStoreSet::Dispatch,
                )
                    .chain(),
            )
            .configure_sets(Update, FileStoreSet::Collect.after(IoTaskSet::all()));
    }
}

fn release_active_path(
    trigger: On<Remove<InFlightStoreIo>>,
    paths: Query<&CanonicalStorePath>,
    mut active_paths: Query<&mut ActiveStorePaths>,
) {
    if let Ok(path) = paths.get(trigger.event_target())
        && let Ok(mut active) = active_paths.single_mut()
    {
        active.0.remove(&path.0);
    }
}
