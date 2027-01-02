use std::marker::PhantomData;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::component::Mutable;
use bevy_ecs::prelude::*;
use serde::{Serialize, de::DeserializeOwned};
use vmux_ecs::{AsyncIoTaskPlugin, AsyncIoTaskSet, FrameSet};

use crate::autosave::{AutoSavePlugin, AutoSaveSet};
use crate::ticket::TicketClock;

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

pub struct DocumentPlugin<T> {
    config: DocumentStoreConfig<T>,
    migrate: Option<fn(u32, &str) -> Result<T, String>>,
    marker: PhantomData<fn() -> T>,
}

impl<T> Default for DocumentPlugin<T> {
    fn default() -> Self {
        Self {
            config: DocumentStoreConfig::default(),
            migrate: None,
            marker: PhantomData,
        }
    }
}

impl<T> DocumentPlugin<T> {
    pub fn new(config: DocumentStoreConfig<T>) -> Self {
        Self {
            config,
            migrate: None,
            marker: PhantomData,
        }
    }

    pub fn with_migration(mut self, migrate: fn(u32, &str) -> Result<T, String>) -> Self {
        self.migrate = Some(migrate);
        self
    }
}

impl<T> Plugin for DocumentPlugin<T>
where
    T: Component<Mutability = Mutable>
        + Clone
        + Default
        + Serialize
        + DeserializeOwned
        + Send
        + Sync
        + 'static,
{
    fn build(&self, app: &mut App) {
        let world = app.world_mut();
        if let Some(entity) = world
            .query_filtered::<Entity, With<DocumentStoreState<T>>>()
            .iter(world)
            .next()
        {
            world.entity_mut(entity).insert(self.config.clone());
        } else {
            world.spawn((
                Name::new(format!("Document {}", std::any::type_name::<T>())),
                T::default(),
                self.config.clone(),
                DocumentStoreState::<T>::default(),
                DocumentRuntime::<T>::default(),
            ));
        }
        app.init_resource::<TicketClock>()
            .add_message::<DocumentLoaded<T>>()
            .add_message::<DocumentSaved<T>>()
            .add_message::<DocumentRecovered<T>>()
            .add_message::<DocumentFlushRequest<T>>()
            .add_message::<DocumentReloadRequest<T>>()
            .add_plugins((
                AutoSavePlugin::<DocumentStoreState<T>>::default(),
                AsyncIoTaskPlugin::<DocumentLoadOutput<T>, DocumentStoreError>::default(),
                AsyncIoTaskPlugin::<DocumentSaveOutput<T>, DocumentStoreError>::default(),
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
            .configure_sets(
                Update,
                (
                    DocumentStoreSet::Collect.in_set(FrameSet::Io),
                    DocumentStoreSet::Sync.in_set(FrameSet::Reconcile),
                    DocumentStoreSet::Dispatch.in_set(FrameSet::Reconcile),
                ),
            )
            .configure_sets(
                Update,
                DocumentStoreSet::Collect.after(AsyncIoTaskSet::all()),
            )
            .configure_sets(
                PostUpdate,
                DocumentStoreSet::Track.in_set(AutoSaveSet::Track),
            );
    }
}
