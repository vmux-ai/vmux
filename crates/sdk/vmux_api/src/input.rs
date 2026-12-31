pub use vmux_ecs::channel::wire::input::KeyModifiers;

#[vmux_api::ui_event(Default, Eq)]
pub struct KeyContextRequest {
    pub keys: Vec<String>,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct KeyClaimsUiState {
    pub keys: Vec<ClaimedKey>,
}

#[derive(Clone, Copy, Debug)]
pub struct KeyClaimLookup<'a>(pub &'a KeyClaimsUiState, pub &'a KeyStroke);

impl<'a> From<KeyClaimLookup<'a>> for Option<&'a str> {
    fn from(input: KeyClaimLookup<'a>) -> Self {
        let KeyClaimLookup(claims, stroke) = input;
        claims
            .keys
            .iter()
            .find(|claimed| claimed.code == stroke.code && claimed.mods == stroke.mods)
            .map(|claimed| claimed.command.as_str())
    }
}

impl From<KeyClaimLookup<'_>> for bool {
    fn from(input: KeyClaimLookup<'_>) -> Self {
        Option::<&str>::from(input).is_some()
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ClaimedKey {
    pub code: String,
    pub mods: KeyModifiers,
    pub command: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct KeyStroke {
    pub key: String,
    #[serde(default)]
    pub code: String,
    pub mods: KeyModifiers,
    pub text: Option<String>,
    #[serde(default)]
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyStrokeKind {
    Modifier,
    Text,
    Other,
}

impl From<&KeyStroke> for KeyStrokeKind {
    fn from(stroke: &KeyStroke) -> Self {
        if matches!(
            stroke.key.as_str(),
            "Shift" | "Control" | "Alt" | "Meta" | "OS" | "Fn" | "CapsLock"
        ) || matches!(
            stroke.code.as_str(),
            "ShiftLeft"
                | "ShiftRight"
                | "ControlLeft"
                | "ControlRight"
                | "AltLeft"
                | "AltRight"
                | "MetaLeft"
                | "MetaRight"
                | "OSLeft"
                | "OSRight"
                | "CapsLock"
        ) {
            return Self::Modifier;
        }
        if !(stroke.mods.ctrl || stroke.mods.alt || stroke.mods.super_key)
            && stroke.key.chars().count() == 1
        {
            return Self::Text;
        }
        Self::Other
    }
}

impl AsRef<str> for KeyStroke {
    fn as_ref(&self) -> &str {
        self.text.as_deref().unwrap_or(self.key.as_str())
    }
}
