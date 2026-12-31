use dioxus::prelude::*;
use vmux_api::editor::EditMode;
use vmux_api::input::{KeyStroke, KeyStrokeKind};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{PressedKey, send};

use crate::event::DocumentKeyInput;

#[derive(Clone, Copy)]
pub(crate) struct EditorFocus {
    input_id: &'static str,
}

impl EditorFocus {
    pub(crate) const CONTAINER_ID: &'static str = "file-container";
    pub(crate) const FILE_INPUT_ID: &'static str = "file-input";
    pub(crate) const FIND_INPUT_ID: &'static str = "file-find-input";
    pub(crate) const CONTAINER: Self = Self {
        input_id: Self::CONTAINER_ID,
    };
    pub(crate) const FILE: Self = Self {
        input_id: Self::FILE_INPUT_ID,
    };
    pub(crate) const FIND: Self = Self {
        input_id: Self::FIND_INPUT_ID,
    };
}

impl From<EditorFocus> for FocusClaim {
    fn from(focus: EditorFocus) -> Self {
        Self::from(focus.input_id)
    }
}

#[derive(Clone, Copy)]
pub(super) struct EditorInput<'a>(
    pub(super) u64,
    pub(super) &'a Event<KeyboardData>,
    pub(super) EditMode,
);

impl From<EditorInput<'_>> for bool {
    fn from(input: EditorInput<'_>) -> Self {
        let Some(stroke) = Option::<KeyStroke>::from(PressedKey(&input.1.data())) else {
            return false;
        };
        if matches!(input.2, EditMode::Insert | EditMode::Replace)
            && KeyStrokeKind::from(&stroke) == KeyStrokeKind::Text
        {
            return false;
        }
        input.1.prevent_default();
        let _ = send(&DocumentKeyInput {
            revision: input.0,
            stroke,
        });
        true
    }
}
