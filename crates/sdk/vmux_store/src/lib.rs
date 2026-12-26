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
pub use file_store::{
    FileLoadRequest, FileLoadResult, FileSaveRequest, FileSaveResult, FileStoreCodec,
    FileStoreError, FileStorePlugin, FileStoreSet, StoreScope, StoreTicket, StoreTicketClock,
};
pub use register::RegisterDomainPlugin;
pub use schema::{Schema, SchemaPlugin, StoreDomain, Types};
pub use state::{Phase, State};
pub use store::StorePlugin;
pub use track::TrackDomainPlugin;
pub use validate::{
    ReflectStoreValidator, RestoreValidationError, RestoreValidator, RestoreValidatorKind,
    RestoreValidatorOps, StoreValidator, StoreValidatorPlugin, StoreValidators,
};
pub use view_prefs::{
    PageViewPrefs, PageViewPrefsChanged, PageViewPrefsPlugin, PageViewPrefsSet, ResetViewPrefs,
    SetSortOrder, SetSplitRatio, SetViewDensity, SetViewFilter, ToggleColumnVisibility,
    ViewDensity, ViewPreference,
};

mod autosave;
mod document;
mod file_store;
pub mod raw;
mod register;
mod schema;
mod state;
mod storage;
mod store;
#[cfg(test)]
mod tests;
mod track;
mod validate;
mod view_prefs;
