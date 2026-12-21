use bevy_ecs::prelude::*;
use serde::Deserialize;
#[cfg(feature = "host")]
use serde_json::{Map, Value};

use crate::state::SettingsSelectOption;

#[cfg_attr(not(feature = "host"), allow(dead_code))]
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

#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub(crate) struct SettingsPath(String);

#[cfg_attr(not(feature = "host"), allow(dead_code))]
impl SettingsPath {
    pub(crate) fn find_in<'a>(&self, fields: &'a [FieldSpec]) -> Option<&'a FieldSpec> {
        if let Some(field) = fields.iter().find(|field| field.path == self.0) {
            return Some(field);
        }
        fields
            .iter()
            .find(|field| Self::from(field.path.as_str()).matches(self))
    }

    #[cfg(feature = "host")]
    pub(crate) fn ordered_keys(
        &self,
        fields: &[FieldSpec],
        object: &Map<String, Value>,
    ) -> Vec<String> {
        let order = self
            .find_in(fields)
            .map(|field| field.order.as_slice())
            .unwrap_or_default();
        let mut keys = Vec::new();
        for key in order {
            if object.contains_key(key) {
                keys.push(key.clone());
            }
        }
        let mut rest = Vec::new();
        for key in object.keys() {
            if !order.iter().any(|ordered| ordered == key) {
                rest.push(key.clone());
            }
        }
        rest.sort();
        keys.extend(rest);
        keys
    }

    fn matches(&self, path: &Self) -> bool {
        let pattern_segments = self.0.split('.').collect::<Vec<_>>();
        let path_segments = path.0.split('.').collect::<Vec<_>>();
        pattern_segments.len() == path_segments.len()
            && pattern_segments
                .iter()
                .zip(path_segments)
                .all(|(pattern, segment)| *pattern == "*" || *pattern == segment)
    }
}

impl From<&str> for SettingsPath {
    fn from(path: &str) -> Self {
        let mut normalized = String::with_capacity(path.len());
        let mut chars = path.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '[' {
                normalized.push(ch);
                continue;
            }
            let mut digits = String::new();
            while chars.peek().is_some_and(char::is_ascii_digit) {
                digits.push(chars.next().unwrap());
            }
            if !digits.is_empty() && chars.next_if_eq(&']').is_some() {
                normalized.push_str("[]");
            } else {
                normalized.push('[');
                normalized.push_str(&digits);
            }
        }
        Self(normalized)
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
            SettingsPath::from("agent.acp[2].command")
                .find_in(&schema.fields)
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            SettingsPath::from("spaces.personal.startup_url")
                .find_in(&schema.fields)
                .unwrap()
                .label
                .as_deref(),
            Some("Startup URL")
        );
    }
}
