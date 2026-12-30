use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};
use vmux_manifest::command::{KeyCombo, Modifiers, ResolvedKey, Shortcut};
use vmux_manifest::settings::{SettingsError, SettingsSection};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Component)]
#[serde(default)]
pub struct ShortcutSettings {
    pub leader: KeyComboDef,
    pub chord_timeout_ms: u64,
    pub repeat_timeout_ms: u64,
    pub bindings: Vec<ShortcutBindingConfig>,
}

impl Default for ShortcutSettings {
    fn default() -> Self {
        Self {
            leader: KeyComboDef {
                key: "b".to_string(),
                ctrl: true,
                shift: false,
                alt: false,
                super_key: false,
            },
            chord_timeout_ms: 1000,
            repeat_timeout_ms: 500,
            bindings: Vec::new(),
        }
    }
}

impl SettingsSection for ShortcutSettings {
    const KEY: Option<&'static str> = Some("shortcuts");

    fn validate_update(&mut self, _path: &str) -> Result<(), SettingsError> {
        let leader = ResolvedKeyCombo::try_from(&self.leader)
            .map_err(SettingsError::ValidationFailed)?
            .0;
        for entry in &self.bindings {
            if matches!(entry.binding, ShortcutDef::Unbind) {
                continue;
            }
            if ResolvedShortcut::try_from((&entry.binding, Some(&leader))).is_err() {
                return Err(SettingsError::ValidationFailed(format!(
                    "unsupported shortcut binding for '{}'",
                    entry.command
                )));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct ShortcutBindingConfig {
    pub command: String,
    pub binding: ShortcutDef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    #[serde(default)]
    pub repeatable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ShortcutDef {
    Direct(KeyComboDef),
    Chord(KeyComboDef, KeyComboDef),
    Leader(KeyComboDef),
    Unbind,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct KeyComboDef {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub super_key: bool,
}

pub(crate) struct ResolvedKeyCombo(pub(crate) KeyCombo);

impl TryFrom<&KeyComboDef> for ResolvedKeyCombo {
    type Error = String;

    fn try_from(def: &KeyComboDef) -> Result<Self, Self::Error> {
        let resolved = ResolvedKey::try_from(def.key.as_str())
            .map_err(|()| format!("unsupported shortcut key '{}'", def.key))?;
        Ok(Self(KeyCombo {
            key: resolved.key,
            modifiers: Modifiers {
                ctrl: def.ctrl,
                shift: def.shift || resolved.implicit_shift,
                alt: def.alt,
                super_key: def.super_key,
            },
        }))
    }
}

pub(crate) struct ResolvedShortcut(pub(crate) Shortcut);

impl TryFrom<(&ShortcutDef, Option<&KeyCombo>)> for ResolvedShortcut {
    type Error = ();

    fn try_from((def, leader): (&ShortcutDef, Option<&KeyCombo>)) -> Result<Self, Self::Error> {
        match def {
            ShortcutDef::Direct(combo) => Ok(Self(Shortcut::Direct(
                ResolvedKeyCombo::try_from(combo).map_err(|_| ())?.0,
            ))),
            ShortcutDef::Chord(prefix, second) => Ok(Self(Shortcut::Chord(
                ResolvedKeyCombo::try_from(prefix).map_err(|_| ())?.0,
                ResolvedKeyCombo::try_from(second).map_err(|_| ())?.0,
            ))),
            ShortcutDef::Leader(second) => {
                let leader = leader.ok_or(())?;
                Ok(Self(Shortcut::Chord(
                    *leader,
                    ResolvedKeyCombo::try_from(second).map_err(|_| ())?.0,
                )))
            }
            ShortcutDef::Unbind => Err(()),
        }
    }
}
