use serde_json::Value;
use vmux_i18n::{Locale, LocalizedText};

use crate::state::SettingsBindingRow;

pub(super) struct ChordComboText(pub(super) String);

impl From<(&Locale, &Value)> for ChordComboText {
    fn from((locale, combo): (&Locale, &Value)) -> Self {
        let mut parts = Vec::new();
        if combo.get("ctrl").and_then(Value::as_bool).unwrap_or(false) {
            parts.push("Ctrl".to_string());
        }
        if combo
            .get("super_key")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            parts.push("⌘".to_string());
        }
        if combo.get("alt").and_then(Value::as_bool).unwrap_or(false) {
            parts.push("Alt".to_string());
        }
        if combo.get("shift").and_then(Value::as_bool).unwrap_or(false) {
            parts.push("Shift".to_string());
        }
        if let Some(key) = combo.get("key").and_then(Value::as_str) {
            let key = match key {
                "ArrowLeft" => "←".to_string(),
                "ArrowRight" => "→".to_string(),
                "ArrowUp" => "↑".to_string(),
                "ArrowDown" => "↓".to_string(),
                "Tab" => "Tab".to_string(),
                "Enter" => "↵".to_string(),
                "Space" | " " => "␣".to_string(),
                key if key.strip_prefix("Key").is_some_and(|rest| rest.len() == 1) => {
                    key.strip_prefix("Key").unwrap_or_default().to_uppercase()
                }
                key if key
                    .strip_prefix("Digit")
                    .is_some_and(|rest| rest.len() == 1) =>
                {
                    key.strip_prefix("Digit").unwrap_or_default().to_string()
                }
                key if key.len() == 1 => key.to_uppercase(),
                key => key.to_string(),
            };
            parts.push(key);
        }
        let text = if parts.is_empty() {
            String::from(LocalizedText(locale, "settings-none"))
        } else {
            parts.join(" + ")
        };
        Self(text)
    }
}

impl From<(&Locale, usize, &Value)> for SettingsBindingRow {
    fn from((locale, index, binding): (&Locale, usize, &Value)) -> Self {
        let command = binding
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("(unknown)")
            .to_string();
        let chord = match binding.get("binding") {
            Some(entry) => {
                if let Some(direct) = entry.get("Direct") {
                    ChordComboText::from((locale, direct)).0
                } else if let Some(leader) = entry.get("Leader") {
                    format!(
                        "{} → {}",
                        String::from(LocalizedText(locale, "schema-leader")),
                        ChordComboText::from((locale, leader)).0
                    )
                } else if let Some(chord) = entry.get("Chord").and_then(Value::as_array) {
                    let mut combinations = Vec::with_capacity(chord.len());
                    for combo in chord {
                        combinations.push(ChordComboText::from((locale, combo)).0);
                    }
                    combinations.join(" → ")
                } else {
                    entry.to_string()
                }
            }
            None => "(none)".to_string(),
        };
        let edit_path = binding.get("binding").and_then(|binding| {
            if binding.get("Direct").is_some() {
                Some(format!("shortcuts.bindings[{index}].binding.Direct"))
            } else if binding.get("Leader").is_some() {
                Some(format!("shortcuts.bindings[{index}].binding.Leader"))
            } else {
                None
            }
        });
        Self {
            command,
            chord,
            edit_path,
        }
    }
}
