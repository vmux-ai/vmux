use bevy_ecs::prelude::*;
use vmux_api::space::SpacesListEvent;

#[derive(Component, Default)]
#[require(
    vmux_ecs::UiState<vmux_api::space::SpacesUiState>,
    SpaceSelection,
    SpacesPageSnapshot
)]
pub struct Spaces;

#[derive(Component, Default)]
pub(crate) struct SpaceSelection(pub(crate) usize);

#[derive(Component, Default)]
pub(crate) struct SpacesPageSnapshot(pub(crate) SpacesListEvent);
