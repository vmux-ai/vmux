use super::readline::Edited;
use crate::dom::DomSelection;
use crate::hooks::KeyClaim;
use crate::key_stroke::PressedKey;
use crate::transport::HostEffect;
use dioxus::prelude::*;
use vmux_api::command_bar::OpenId;
use vmux_api::input::{KeyClaimLookup, KeyStroke};

#[derive(Clone, Copy, PartialEq)]
pub struct PaletteInput {
    pub last_focus_open_id: Signal<OpenId>,
    pub last_host_input: Signal<(OpenId, u64)>,
}

impl From<()> for PaletteInput {
    fn from((): ()) -> Self {
        Self {
            last_focus_open_id: use_signal(|| OpenId(u64::MAX)),
            last_host_input: use_signal(|| (OpenId(u64::MAX), 0)),
        }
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

#[derive(Clone, Copy)]
pub struct CommandBarField {
    pub input_id: &'static str,
}

impl CommandBarField {
    pub const INPUT_ID: &str = "command-bar-input";
    pub const DEFAULT: Self = Self {
        input_id: Self::INPUT_ID,
    };
}

#[derive(Clone, Copy)]
pub struct Readline {
    pub input_id: &'static str,
}

impl TryFrom<(Readline, &KeyboardEvent, KeyClaim, &str, &str)> for Edited {
    type Error = ();

    fn try_from(
        (readline, event, keys, query, ghost): (Readline, &KeyboardEvent, KeyClaim, &str, &str),
    ) -> Result<Self, ()> {
        let modifiers = event.modifiers();
        let plain_meta = modifiers.contains(Modifiers::META)
            && !modifiers.contains(Modifiers::CONTROL)
            && !modifiers.contains(Modifiers::ALT)
            && !modifiers.contains(Modifiers::SHIFT);
        if plain_meta && event.code() == Code::KeyA {
            event.prevent_default();
            event.stop_propagation();
            let _ = bool::from(HostEffect::SelectText {
                element: readline.input_id.to_string(),
            });
            return Ok(Self {
                value: query.to_string(),
                caret: query.len(),
            });
        }
        let stroke = Option::<KeyStroke>::from(PressedKey(&event.data())).ok_or(())?;
        let claims = keys.claims.read();
        let command = Option::<&str>::from(KeyClaimLookup(&claims, &stroke))
            .map(str::to_string)
            .ok_or(())?;
        if Self::try_from((command.as_str(), "", 0, "")).is_err() {
            return Err(());
        }

        event.prevent_default();
        event.stop_propagation();
        let edited = Self::try_from((
            command.as_str(),
            query,
            DomSelection::from(readline.input_id).start,
            ghost,
        ))?;
        let _ = bool::from(HostEffect::PlaceCaret {
            element: readline.input_id.to_string(),
            byte: edited.caret,
        });
        Ok(edited)
    }
}
