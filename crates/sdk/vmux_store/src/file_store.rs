use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_task::{IoTaskPlugin, IoTaskSet};

pub use types::{
    FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
    FileStoreError, FileStoreSet, StoreScope, StoreTicket, StoreTicketClock,
};
use types::{LoadedSnapshot, QueueOrder, SavedSnapshot};

mod queue;
#[cfg(test)]
mod tests;
mod types;

pub struct FileStorePlugin<S: FileStoreCodec>(PhantomData<fn() -> S>);

impl<S: FileStoreCodec> Default for FileStorePlugin<S> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<S: FileStoreCodec> Plugin for FileStorePlugin<S> {
    fn build(&self, app: &mut App) {
        app.init_resource::<StoreTicketClock>()
            .init_resource::<QueueOrder<S>>()
            .add_message::<FileLoadRequest<S>>()
            .add_message::<FileLoadResult<S>>()
            .add_message::<FileSaveRequest<S>>()
            .add_message::<FileSaveResult<S>>()
            .add_plugins(IoTaskPlugin::<(LoadedSnapshot<S>, SavedSnapshot<S>)>::default())
            .configure_sets(
                Update,
                (
                    FileStoreSet::Collect,
                    FileStoreSet::Admit,
                    FileStoreSet::Dispatch,
                )
                    .chain(),
            )
            .configure_sets(Update, FileStoreSet::Collect.after(IoTaskSet::all()))
            .add_observer(queue::release_scope::<S>)
            .add_systems(
                Update,
                (queue::collect_loads::<S>, queue::collect_saves::<S>)
                    .in_set(FileStoreSet::Collect),
            )
            .add_systems(
                Update,
                (queue::admit_loads::<S>, queue::admit_saves::<S>)
                    .chain()
                    .in_set(FileStoreSet::Admit),
            )
            .add_systems(Update, queue::dispatch::<S>.in_set(FileStoreSet::Dispatch));
    }

    fn is_unique(&self) -> bool {
        false
    }
}
