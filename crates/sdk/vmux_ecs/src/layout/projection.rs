use bevy_ecs::prelude::*;
use vmux_api::extension::{ExtensionPopupEvent, ExtensionPopupSizeEvent, ExtensionsUiState};
use vmux_api::layout::TabBoundaryState;

use crate::event::space::{SpaceFormState, SpacesListEvent};

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ProjectProjection(pub TabBoundaryState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct SpacesProjection(pub SpacesListEvent);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct SpaceFormProjection(pub SpaceFormState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ExtensionLayoutProjection(pub ExtensionsUiState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ExtensionPopupProjection(pub ExtensionPopupEvent);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct ExtensionPopupSizeProjection(pub ExtensionPopupSizeEvent);
