use super::readline::Edited;
use crate::dom::{DomCaret, DomSelection};
use crate::focus::FocusClaim;
use crate::hooks::KeyClaim;
use crate::transport::{HostBinding, HostEffect};
use dioxus::prelude::*;
use vmux_api::command_bar::{CommandBarOpenEvent, OpenId};

#[derive(Clone, Copy, PartialEq)]
pub struct PaletteInput {
    pub last_focus_open_id: Signal<OpenId>,
    pub last_host_input: Signal<(OpenId, u64)>,
}

impl PaletteInput {
    pub fn use_hook() -> Self {
        Self {
            last_focus_open_id: use_signal(|| OpenId(u64::MAX)),
            last_host_input: use_signal(|| (OpenId(u64::MAX), 0)),
        }
    }
    pub fn refocus(&mut self, open_id: OpenId) -> bool {
        if !open_id.should_refocus((self.last_focus_open_id)()) {
            return false;
        }
        self.last_focus_open_id.set(open_id);
        true
    }

    pub fn apply_host_input(&mut self, open_id: OpenId, revision: u64, input_id: &'static str) {
        if revision == 0 {
            return;
        }
        let (last_open_id, last_revision) = (self.last_host_input)();
        if last_open_id != open_id {
            self.last_host_input.set((open_id, revision));
            return;
        }
        if revision <= last_revision {
            return;
        }
        self.last_host_input.set((open_id, revision));
        HostBinding::emit_effect(HostEffect::CaretToEnd {
            element: input_id.to_string(),
        });
    }
}

pub struct TypedDigit(pub usize);

impl TryFrom<&KeyboardEvent> for TypedDigit {
    type Error = ();

    fn try_from(event: &KeyboardEvent) -> Result<Self, Self::Error> {
        let mods = event.modifiers();
        if mods.meta() || mods.ctrl() || mods.alt() {
            return Err(());
        }
        let Key::Character(typed) = event.key() else {
            return Err(());
        };
        let character = typed.chars().next().ok_or(())?;
        if !character.is_ascii_digit() {
            return Err(());
        }
        let digit = character.to_digit(10).ok_or(())?;
        Ok(Self(digit as usize))
    }
}

pub struct CommandBarField {
    input_id: &'static str,
}

impl CommandBarField {
    pub const INPUT_ID: &str = "command-bar-input";
    pub const DEFAULT: Self = Self {
        input_id: Self::INPUT_ID,
    };

    pub fn focus(&self, opened: &CommandBarOpenEvent) {
        if opened.caret_at_end {
            FocusClaim::new(self.input_id).caret_at_end().request();
            return;
        }
        FocusClaim::new(self.input_id).request();
        DomCaret::select_all_in_next_frame(self.input_id);
    }
}

pub struct Readline {
    input_id: &'static str,
}

impl Readline {
    pub const fn new(input_id: &'static str) -> Self {
        Self { input_id }
    }

    pub fn chord(
        &self,
        event: &KeyboardEvent,
        keys: KeyClaim,
        query: &str,
        ghost: &str,
    ) -> Option<String> {
        let modifiers = event.modifiers();
        let plain_meta = modifiers.contains(Modifiers::META)
            && !modifiers.contains(Modifiers::CONTROL)
            && !modifiers.contains(Modifiers::ALT)
            && !modifiers.contains(Modifiers::SHIFT);
        if plain_meta && event.code() == Code::KeyA {
            event.prevent_default();
            event.stop_propagation();
            HostBinding::emit_effect(HostEffect::SelectText {
                element: self.input_id.to_string(),
            });
            return Some(query.to_string());
        }
        let command = keys.command(event)?;
        if Edited::try_from((command.as_str(), "", 0, "")).is_err() {
            return None;
        }

        event.prevent_default();
        event.stop_propagation();
        let edited = Edited::try_from((
            command.as_str(),
            query,
            DomSelection::from(self.input_id).start,
            ghost,
        ))
        .ok()?;
        HostBinding::emit_effect(HostEffect::PlaceCaret {
            element: self.input_id.to_string(),
            byte: edited.caret,
        });
        Some(edited.value)
    }
}
