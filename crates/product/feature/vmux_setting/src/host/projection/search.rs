use serde_json::Value;

use crate::schema::{FieldSpec, SectionSpec, SettingsPath, SettingsSchema};

pub(super) struct SectionSearchText(pub(super) String);

impl From<(&SectionSpec, &Value, &SettingsSchema)> for SectionSearchText {
    fn from((spec, value, schema): (&SectionSpec, &Value, &SettingsSchema)) -> Self {
        let mut tokens = Vec::new();
        for part in [
            Some(spec.id.as_str()),
            Some(spec.title.as_str()),
            spec.description.as_deref(),
            Some(spec.root_path.as_str()),
        ]
        .into_iter()
        .flatten()
        {
            if !part.is_empty() {
                tokens.push(part.to_lowercase());
            }
        }
        tokens.extend(SearchValueTokens::from((value, spec.root_path.as_str(), schema)).0);
        Self(tokens.join("\n"))
    }
}

struct SearchValueTokens(Vec<String>);

impl From<(&Value, &str, &SettingsSchema)> for SearchValueTokens {
    fn from((value, parent_path, schema): (&Value, &str, &SettingsSchema)) -> Self {
        let mut tokens = Vec::new();
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    let path = match parent_path.is_empty() {
                        true => key.clone(),
                        false => format!("{parent_path}.{key}"),
                    };
                    if !key.is_empty() {
                        tokens.push(key.to_lowercase());
                    }
                    if !path.is_empty() {
                        tokens.push(path.to_lowercase());
                    }
                    if let Some(spec) =
                        Option::<&FieldSpec>::from(SettingsPath(path.as_str(), &schema.fields))
                    {
                        for text in [
                            spec.label.as_deref(),
                            spec.description.as_deref(),
                            spec.hint.as_deref(),
                            spec.placeholder.as_deref(),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            if !text.is_empty() {
                                tokens.push(text.to_lowercase());
                            }
                        }
                        for option in &spec.options {
                            if !option.value.is_empty() {
                                tokens.push(option.value.to_lowercase());
                            }
                            if !option.label.is_empty() {
                                tokens.push(option.label.to_lowercase());
                            }
                        }
                    }
                    tokens.extend(Self::from((value, path.as_str(), schema)).0);
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    let path = format!("{parent_path}[{index}]");
                    tokens.extend(Self::from((item, path.as_str(), schema)).0);
                }
            }
            Value::String(value) if !value.is_empty() => tokens.push(value.to_lowercase()),
            Value::Number(value) => tokens.push(value.to_string().to_lowercase()),
            Value::Bool(value) => tokens.push(value.to_string()),
            Value::String(_) | Value::Null => {}
        }
        Self(tokens)
    }
}
