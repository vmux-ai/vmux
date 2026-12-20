use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};
use vmux_feature::settings::SettingsSection;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Resource)]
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

    fn validate_update(&mut self, _path: &str) -> Result<(), String> {
        let leader = self
            .leader
            .to_key_combo()
            .ok_or_else(|| format!("unsupported shortcut key '{}'", self.leader.key))?;
        for entry in &self.bindings {
            if matches!(entry.binding, ShortcutDef::Unbind) {
                continue;
            }
            if entry.binding.to_shortcut_with_leader(&leader).is_none() {
                return Err(format!(
                    "unsupported shortcut binding for '{}'",
                    entry.command
                ));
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

impl ShortcutDef {
    pub fn to_shortcut(&self) -> Option<vmux_command::Shortcut> {
        match self {
            ShortcutDef::Direct(combo) => {
                Some(vmux_command::Shortcut::Direct(combo.to_key_combo()?))
            }
            ShortcutDef::Chord(prefix, second) => Some(vmux_command::Shortcut::Chord(
                prefix.to_key_combo()?,
                second.to_key_combo()?,
            )),
            ShortcutDef::Leader(_) | ShortcutDef::Unbind => None,
        }
    }

    pub fn to_shortcut_with_leader(
        &self,
        leader: &vmux_command::KeyCombo,
    ) -> Option<vmux_command::Shortcut> {
        match self {
            ShortcutDef::Direct(combo) => {
                Some(vmux_command::Shortcut::Direct(combo.to_key_combo()?))
            }
            ShortcutDef::Chord(prefix, second) => Some(vmux_command::Shortcut::Chord(
                prefix.to_key_combo()?,
                second.to_key_combo()?,
            )),
            ShortcutDef::Leader(second) => Some(vmux_command::Shortcut::Chord(
                *leader,
                second.to_key_combo()?,
            )),
            ShortcutDef::Unbind => None,
        }
    }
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

impl KeyComboDef {
    pub fn to_key_combo(&self) -> Option<vmux_command::KeyCombo> {
        let resolved = vmux_command::ResolvedKey::parse(&self.key)?;
        Some(vmux_command::KeyCombo {
            key: resolved.key,
            modifiers: vmux_command::Modifiers {
                ctrl: self.ctrl,
                shift: self.shift || resolved.implicit_shift,
                alt: self.alt,
                super_key: self.super_key,
            },
        })
    }
}
