use bevy_ecs::prelude::*;
use serde::Deserialize;

use crate::state::SettingsSelectOption;

#[derive(Component, Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsSchema {
    #[serde(default)]
    pub sections: Vec<SectionSpec>,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SettingsPreviewSpec {
    pub demo_slug: String,
    pub caption_key: String,
    #[serde(default)]
    pub video_url: Option<String>,
    #[serde(default)]
    pub poster_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SectionSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub preview: Option<SettingsPreviewSpec>,
    #[serde(default)]
    pub synthetic_keys: Vec<String>,
    pub root_path: String,
    #[serde(default)]
    pub order: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FieldSpec {
    pub path: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub placeholder: Option<String>,
    #[serde(default)]
    pub widget: Option<WidgetKind>,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub omit: bool,
    #[serde(default)]
    pub step: Option<f64>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub options: Vec<SettingsSelectOption>,
    #[serde(default)]
    pub(super) options_source: Option<SettingsOptionsSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub(super) enum WidgetKind {
    LeaderKbd,
    BindingsList,
    Select,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub(super) enum SettingsOptionsSource {
    Locale,
}

pub(crate) struct SettingsPath<'a>(pub(crate) &'a str, pub(crate) &'a [FieldSpec]);

impl<'a> From<SettingsPath<'a>> for Option<&'a FieldSpec> {
    fn from(lookup: SettingsPath<'a>) -> Self {
        let mut normalized = String::with_capacity(lookup.0.len());
        let mut chars = lookup.0.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '[' {
                normalized.push(ch);
                continue;
            }
            let mut digits = String::new();
            while let Some(digit) = chars.next_if(char::is_ascii_digit) {
                digits.push(digit);
            }
            if !digits.is_empty() && chars.next_if_eq(&']').is_some() {
                normalized.push_str("[]");
            } else {
                normalized.push('[');
                normalized.push_str(&digits);
            }
        }
        if let Some(field) = lookup.1.iter().find(|field| field.path == normalized) {
            return Some(field);
        }
        let path_segments = normalized.split('.').collect::<Vec<_>>();
        lookup.1.iter().find(|field| {
            let mut pattern = String::with_capacity(field.path.len());
            let mut pattern_chars = field.path.chars().peekable();
            while let Some(ch) = pattern_chars.next() {
                if ch != '[' {
                    pattern.push(ch);
                    continue;
                }
                let mut digits = String::new();
                while let Some(digit) = pattern_chars.next_if(char::is_ascii_digit) {
                    digits.push(digit);
                }
                if !digits.is_empty() && pattern_chars.next_if_eq(&']').is_some() {
                    pattern.push_str("[]");
                } else {
                    pattern.push('[');
                    pattern.push_str(&digits);
                }
            }
            let pattern_segments = pattern.split('.').collect::<Vec<_>>();
            pattern_segments.len() == path_segments.len()
                && pattern_segments
                    .iter()
                    .zip(&path_segments)
                    .all(|(segment, actual)| *segment == "*" || segment == actual)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_lookup_matches_array_indexes_and_dynamic_map_keys() {
        let schema = SettingsSchema {
            fields: vec![
                FieldSpec {
                    path: "agent.acp[].command".into(),
                    label: Some("Command".into()),
                    ..Default::default()
                },
                FieldSpec {
                    path: "spaces.*.startup_url".into(),
                    label: Some("Startup URL".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        assert_eq!(
            Option::<&FieldSpec>::from(SettingsPath("agent.acp[2].command", &schema.fields))
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            Option::<&FieldSpec>::from(SettingsPath("spaces.personal.startup_url", &schema.fields))
                .unwrap()
                .label
                .as_deref(),
            Some("Startup URL")
        );
    }
}
