use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_ui::i18n::Locale;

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

#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub(crate) struct SettingsSchemaView<'a>(pub(crate) &'a SettingsSchema);

#[cfg_attr(not(feature = "host"), allow(dead_code))]
impl<'a> SettingsSchemaView<'a> {
    pub fn field(self, path: &str) -> Option<&'a FieldSpec> {
        if let Some(field) = self.0.fields.iter().find(|field| field.path == path) {
            return Some(field);
        }
        let path = SettingsPath::from(path);
        self.0
            .fields
            .iter()
            .find(|field| SettingsPath::from(field.path.as_str()).matches(&path))
    }
}

#[cfg_attr(not(feature = "host"), allow(dead_code))]
pub(crate) struct SettingsSchemaMut<'a>(pub(crate) &'a mut SettingsSchema);

#[cfg_attr(not(feature = "host"), allow(dead_code))]
impl SettingsSchemaMut<'_> {
    pub(crate) fn localize(&mut self, locale: &Locale) {
        for section in &mut self.0.sections {
            section.title = locale.translate(&section.title);
            if let Some(description) = &mut section.description {
                *description = locale.translate(description);
            }
            if let Some(preview) = &mut section.preview {
                preview.caption_key = locale.translate(&preview.caption_key);
            }
        }
        for field in &mut self.0.fields {
            Self::localize_text(&mut field.label, locale);
            Self::localize_text(&mut field.description, locale);
            Self::localize_text(&mut field.hint, locale);
            for option in &mut field.options {
                option.label = locale.translate(&option.label);
            }
            if field.options_source == Some(SettingsOptionsSource::Locale) {
                field.options = vec![SettingsSelectOption {
                    value: "system".to_string(),
                    label: locale.translate("schema-system"),
                }];
                for available in Locale::available() {
                    field.options.push(SettingsSelectOption {
                        value: available.as_str().to_string(),
                        label: available.name().to_string(),
                    });
                }
            }
        }
    }

    fn localize_text(value: &mut Option<String>, locale: &Locale) {
        if let Some(value) = value {
            *value = locale.translate(value);
        }
    }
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
struct SettingsPath(String);

#[cfg_attr(not(feature = "host"), allow(dead_code))]
impl SettingsPath {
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
            SettingsSchemaView(&schema)
                .field("agent.acp[2].command")
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            SettingsSchemaView(&schema)
                .field("spaces.personal.startup_url")
                .unwrap()
                .label
                .as_deref(),
            Some("Startup URL")
        );
    }
}
