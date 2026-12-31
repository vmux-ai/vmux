use crate::hooks::use_ui_state::use_ui_state;
use crate::key_stroke::PressedKey;
use crate::transport::HostBinding;
use crate::transport::event_listener::send;
use dioxus::prelude::*;
use vmux_api::input::{
    KeyClaimLookup, KeyClaimsUiState, KeyContextRequest, KeyStroke, KeyStrokeKind,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclaimed {
    Types,
    Forwards,
}

pub fn use_key_claim(
    unclaimed: Unclaimed,
    context: impl Fn() -> Vec<String> + 'static,
) -> KeyClaim {
    let claims = use_ui_state::<KeyClaimsUiState>().state;
    let resolves = use_hook(|| {
        HostBinding::try_from(())
            .ok()
            .is_some_and(|host| host.0.resolves_keys)
    });

    use_effect(move || {
        if !resolves {
            return;
        }
        let _ = send(&KeyContextRequest { keys: context() });
    });

    KeyClaim {
        claims,
        unclaimed,
        resolves,
    }
}

#[derive(Clone, Copy)]
pub struct KeyClaim {
    pub claims: Signal<KeyClaimsUiState>,
    pub unclaimed: Unclaimed,
    pub resolves: bool,
}

pub struct ClaimedCommand(pub Option<String>);

impl From<(&KeyClaim, &Event<KeyboardData>)> for ClaimedCommand {
    fn from((claim, event): (&KeyClaim, &Event<KeyboardData>)) -> Self {
        let Some(stroke) = Option::<KeyStroke>::from(PressedKey(&event.data())) else {
            return Self(None);
        };
        let claims = claim.claims.read();
        Self(Option::<&str>::from(KeyClaimLookup(&claims, &stroke)).map(str::to_string))
    }
}

pub struct KeyClaimed;

impl<F: FnOnce(KeyStroke) -> bool> From<(&KeyClaim, &Event<KeyboardData>, F)> for KeyClaimed {
    fn from((claim, event, wanted_locally): (&KeyClaim, &Event<KeyboardData>, F)) -> Self {
        let data = event.data();
        let Some(stroke) = Option::<KeyStroke>::from(PressedKey(&data)) else {
            return Self;
        };
        if KeyStrokeKind::from(&stroke) == KeyStrokeKind::Modifier {
            return Self;
        }
        let should_send = if wanted_locally(stroke.clone()) {
            false
        } else if bool::from(KeyClaimLookup(&claim.claims.read(), &stroke)) {
            true
        } else {
            match claim.unclaimed {
                Unclaimed::Types => false,
                Unclaimed::Forwards => true,
            }
        };
        if !should_send {
            return Self;
        }
        event.prevent_default();
        let _ = send(&stroke);
        Self
    }
}
