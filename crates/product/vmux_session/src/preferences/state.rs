use bevy_ecs::prelude::*;
pub use vmux_contract::session::preferences::{
    Choice, Described, File, FilePath, Kind, OptionId, Preference, ProfileRequested, Queued, Ready,
    RememberMode, RememberModel, RememberModels, RememberModes, RetryPreferences, Root, Selection,
    SourceUrl,
};

use super::codec::Content;

#[derive(Event)]
pub(crate) struct Loaded {
    pub(crate) file: Entity,
    pub(crate) content: Content,
}

#[derive(EntityEvent)]
pub(crate) struct Drain {
    #[event_target]
    pub(crate) file: Entity,
}

#[derive(EntityEvent)]
pub(super) struct Apply<T: Component> {
    #[event_target]
    pub(super) file: Entity,
    pub(super) request: T,
}
