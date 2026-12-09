use serde_json::Value;
use vmux_ui::i18n::Locale;

use crate::state::SettingsBindingRow;

pub(super) struct ShortcutChordFormatter<'a>(pub(super) &'a Locale);

impl ShortcutChordFormatter<'_> {
    pub(super) fn project_binding_row(&self, index: usize, binding: &Value) -> SettingsBindingRow {
        let command = binding
            .get("command")
            .and_then(Value::as_str)
            .unwrap_or("(unknown)")
            .to_string();
        let chord = binding
            .get("binding")
            .map(|binding| self.chord_binding(binding))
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

    pub(super) fn chord_combo(&self, combo: &Value) -> String {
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
        if parts.is_empty() {
            self.0.translate("settings-none")
        } else {
            parts.join(" + ")
        }
    }

    fn chord_binding(&self, binding: &Value) -> String {
        if let Some(direct) = binding.get("Direct") {
            return self.chord_combo(direct);
        }
        if let Some(leader) = binding.get("Leader") {
            return format!(
                "{} → {}",
                self.0.translate("schema-leader"),
                self.chord_combo(leader)
            );
        }
        if let Some(chord) = binding.get("Chord").and_then(Value::as_array) {
            let mut combinations = Vec::with_capacity(chord.len());
            for combo in chord {
                combinations.push(self.chord_combo(combo));
            }
            return combinations.join(" → ");
        }
        binding.to_string()
    }
}
