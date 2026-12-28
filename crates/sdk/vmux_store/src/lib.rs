extern crate self as vmux_store;

pub use bevy_app::App;
pub use bevy_ecs::prelude::With;
pub use bevy_reflect::TypeRegistry;
pub use bevy_world_serialization::WorldFilter;
pub use moonshine_save::prelude::Save;
pub use vmux_macro::store;

pub use autosave::{
    AutoSave, AutoSavePaused, AutoSavePlugin, AutoSavePolicy, AutoSaveSet, Dirty, StorePath,
    StoreWriteRequest, StoreWriteResult,
};
pub use document::{
    DocumentFlushRequest, DocumentFormat, DocumentLoaded, DocumentPlugin, DocumentRecovered,
    DocumentReloadRequest, DocumentSaved, DocumentStoreConfig, DocumentStoreError,
    DocumentStorePhase, DocumentStoreSet, DocumentStoreState, DocumentWriteMode,
};
pub use register::RegisterDomainPlugin;
pub use ron_document::{
    RonDocument, RonDocumentDirty, RonDocumentError, RonDocumentPath, RonDocumentPlugin,
    RonDocumentSet, RonDocumentStatus,
};
pub use schema::{Schema, SchemaPlugin, StoreDomain, Types};
pub use snapshot::{
    LoadSnapshotRequest, LoadWorldSnapshot, SaveEntity, SaveSnapshotRequest, SaveWorldSnapshot,
    SnapshotError, SnapshotFailed, SnapshotLoaded, SnapshotPlugin, SnapshotSaved, SnapshotSet,
    UnloadEntity,
};
pub use state::{Phase, State};
pub use store::StorePlugin;
pub use ticket::{StoreScope, StoreTicket, StoreTicketClock};
pub use track::TrackDomainPlugin;
pub use validate::{
    ReflectStoreValidator, RestoreValidationError, RestoreValidator, RestoreValidatorKind,
    RestoreValidatorOps, StoreValidator, StoreValidatorPlugin, StoreValidators,
};

mod autosave;
mod document;
pub mod raw;
mod register;
mod ron_document;
mod schema;
pub mod snapshot;
mod state;
mod storage;
mod store;
#[cfg(test)]
mod tests;
mod ticket;
mod track;
mod validate;
