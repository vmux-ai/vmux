use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_task::{IoTaskPlugin, IoTaskSet};

pub use types::{
    FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
    FileStoreError, FileStoreSet, StoreScope, StoreTicket, StoreTicketClock, StoreTicketIssuer,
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
        if !app.world().contains_resource::<types::ActiveStorePaths>() {
            app.init_resource::<types::ActiveStorePaths>()
                .add_observer(types::release_active_path);
        }
        app.init_resource::<StoreTicketClock>()
            .init_resource::<QueueOrder<S>>()
            .add_message::<FileLoadRequest<S>>()
            .add_message::<FileLoadResult<S>>()
            .add_message::<FileSaveRequest<S>>()
            .add_message::<FileSaveResult<S>>()
            .add_plugins((
                IoTaskPlugin::<(LoadedSnapshot<S>, SavedSnapshot<S>)>::default(),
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
