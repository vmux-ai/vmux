use crate::event::{DocumentKeyInput, DocumentTextInput};
use dioxus::prelude::*;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{PressedKey, send};
use vmux_ui::ime::ImeGuard;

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
    pub(super) fn commit(self, mut field: Signal<String>, text: String) {
        if text.is_empty() {
            return;
        }
        if send(&DocumentTextInput {
            revision: self.0,
            text,
        })
        .is_err()
        {
            return;
        }
        field.set(String::new());
    }

    pub(super) fn forward_key(
        self,
        event: &Event<KeyboardData>,
        mode: vmux_api::editor::EditMode,
    ) -> bool {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct PreeditField(bool);

impl From<ImeGuard> for PreeditField {
    fn from(ime: ImeGuard) -> Self {
        Self(ime.active())
    }
}

impl PreeditField {
    pub(super) fn text_color(self) -> &'static str {
        match self.0 {
            true => "inherit",
            false => "transparent",
        }
    }

    pub(super) fn caret_class(self) -> &'static str {
        match self.0 {
            true => "",
            false => "caret-transparent",
        }
    }

    pub(super) fn owns_caret(self) -> bool {
        self.0
    }
}
