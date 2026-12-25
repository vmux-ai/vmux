use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::SessionSet;

pub(crate) use import::ImportLeases;
use import::ImportPlugin;
use ingest::IngestPlugin;
#[cfg(feature = "app")]
pub use types::NativeContext;
pub use types::{
    ArchiveObservedAt, ArchiveRead, ArchiveWrite, ArchiveWritten, ArchiveWrittenAt,
    ArchivesReceived, Capability, ConversationTitle, Destination, DestinationOps, Discovery,
    Entries, Entry, Generation, Import, ImportRequested, Imported, LastPrompt, Opened, Opening,
    Origin, Prepared, Read, Ready, Received, Record, Source, Started,
};

mod import;
mod ingest;
#[cfg(test)]
mod tests;
mod types;

pub struct ProviderPlugin;

impl BevyPlugin for ProviderPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SessionSet::CatalogPrepared, SessionSet::CatalogReady).chain(),
        )
        .configure_sets(
            Update,
            (
                Prepared.in_set(SessionSet::CatalogPrepared),
                Ready.in_set(SessionSet::CatalogReady),
            ),
        )
        .configure_sets(
            Update,
            (IngestSet, ImportSet)
                .chain()
                .in_set(Ready)
                .after(SessionSet::CatalogPrepared)
                .before(crate::mutation::ReceiveSet),
        )
        .add_plugins((IngestPlugin, ImportPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct IngestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ImportSet;
