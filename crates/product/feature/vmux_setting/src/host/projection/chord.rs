use serde_json::Value;
use vmux_ui::i18n::Locale;

use super::SettingsRenderProjection;
use crate::state::SettingsBindingRow;

impl SettingsRenderProjection {
    pub(super) fn project_binding_row(
        index: usize,
        binding: &Value,
        locale: &Locale,
    ) -> SettingsBindingRow {
        let command = binding
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("(unknown)")
            .to_string();
        let chord = binding
            .get("binding")
            .map(|binding| Self::chord_binding(binding, locale))
            .unwrap_or_else(|| "(none)".to_string());
        let edit_path = binding.get("binding").and_then(|binding| {
            if binding.get("Direct").is_some() {
                Some(format!("shortcuts.bindings[{index}].binding.Direct"))
            } else if binding.get("Leader").is_some() {
                Some(format!("shortcuts.bindings[{index}].binding.Leader"))
            } else {
                None
            }
        });
        SettingsBindingRow {
            command,
            chord,
            edit_path,
        }
    }

    pub(super) fn chord_combo(combo: &Value, locale: &Locale) -> String {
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
                "Space" => "␣".to_string(),
                key if key.len() == 1 => key.to_uppercase(),
                key => key.to_string(),
            };
            parts.push(key);
        }
        if parts.is_empty() {
            locale.translate("settings-none")
        } else {
            parts.join(" + ")
        }
    }

    fn chord_binding(binding: &Value, locale: &Locale) -> String {
        if let Some(direct) = binding.get("Direct") {
            return Self::chord_combo(direct, locale);
        }
        if let Some(leader) = binding.get("Leader") {
            return format!(
                "{} → {}",
                locale.translate("schema-leader"),
                Self::chord_combo(leader, locale)
            );
        }
        if let Some(chord) = binding.get("Chord").and_then(Value::as_array) {
            let mut combinations = Vec::with_capacity(chord.len());
            for combo in chord {
                combinations.push(Self::chord_combo(combo, locale));
            }
            return combinations.join(" → ");
        }
        binding.to_string()
    }
}
