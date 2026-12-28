use vmux_ecs::{UiState, UiStateWrite};

use crate::event::FileUiState;

pub type FileUiStateUpdates = UiState<FileUiState>;
pub type FileUiStateWrite = UiStateWrite<FileUiState>;
