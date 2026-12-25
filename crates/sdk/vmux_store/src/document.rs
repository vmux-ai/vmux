use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use vmux_task::{IoTaskPlugin, IoTaskSet};

use crate::autosave::{AutoSavePlugin, AutoSaveSet};
use crate::file_store::StoreTicketClock;

pub use types::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentRecovered, DocumentReloadRequest,
    DocumentSaved, DocumentStoreConfig, DocumentStoreError, DocumentStorePhase, DocumentStoreSet,
    DocumentStoreState, DocumentWriteMode,
};
use types::{DocumentLoadOutput, DocumentRuntime, DocumentSaveOutput};

mod queue;
mod sync;
#[cfg(test)]
mod tests;
mod types;

pub struct DocumentStorePlugin<T> {
    migrate: Option<fn(u32, &str) -> Result<T, String>>,
    marker: PhantomData<fn() -> T>,
}

impl<T> Default for DocumentStorePlugin<T> {
    fn default() -> Self {
        Self {
            migrate: None,
            marker: PhantomData,
        }
    }
}

impl<T> DocumentStorePlugin<T> {
    pub const fn with_migration(migrate: fn(u32, &str) -> Result<T, String>) -> Self {
        Self {
            migrate: Some(migrate),
            marker: PhantomData,
        }
    }
}

impl<T> Plugin for DocumentStorePlugin<T>
where
    T: Resource<Mutability = Mutable>
        + Clone
        + Default
        + Serialize
        + DeserializeOwned
        + Send
        + Sync
        + 'static,
{
    fn build(&self, app: &mut App) {
        app.init_resource::<StoreTicketClock>()
            .init_resource::<T>()
            .init_resource::<DocumentStoreConfig<T>>()
            .init_resource::<DocumentStoreState<T>>()
            .init_resource::<DocumentRuntime<T>>()
            .add_message::<DocumentLoaded<T>>()
            .add_message::<DocumentSaved<T>>()
            .add_message::<DocumentRecovered<T>>()
            .add_message::<DocumentFlushRequest<T>>()
            .add_message::<DocumentReloadRequest<T>>()
            .add_plugins((
                AutoSavePlugin::<DocumentStoreState<T>>::default(),
                IoTaskPlugin::<DocumentLoadOutput<T>, DocumentStoreError>::default(),
                IoTaskPlugin::<DocumentSaveOutput<T>, DocumentStoreError>::default(),
                queue::DocumentQueuePlugin::<T> {
                    migrate: self.migrate,
                    marker: PhantomData,
                },
                sync::DocumentSyncPlugin::<T>::default(),
            ))
            .configure_sets(
                Update,
                (
                    DocumentStoreSet::Collect,
                    DocumentStoreSet::Sync,
                    DocumentStoreSet::Dispatch,
                )
                    .chain(),
            )
            .configure_sets(Update, DocumentStoreSet::Collect.after(IoTaskSet::all()))
            .configure_sets(
                PostUpdate,
                DocumentStoreSet::Track.in_set(AutoSaveSet::Track),
            );
    }
}
