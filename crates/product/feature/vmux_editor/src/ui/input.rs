use dioxus::prelude::*;
use vmux_api::editor::EditMode;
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

    pub(crate) fn request(self) {
        FocusClaim::new(self.input_id).request();
    }
}

#[derive(Clone, Copy)]
pub(super) struct EditorInput(pub(super) u64);

impl EditorInput {
    pub(super) fn forward_key(self, event: &Event<KeyboardData>, mode: EditMode) -> bool {
        let Some(stroke) = PressedKey::new(&event.data()).stroke() else {
            return false;
        };
        if mode.accepts_text() && stroke.is_text_input() {
            return false;
        }
        event.prevent_default();
        let _ = send(&DocumentKeyInput {
            revision: self.0,
            stroke,
        });
        true
    }
}
