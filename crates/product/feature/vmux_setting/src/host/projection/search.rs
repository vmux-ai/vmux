use serde_json::Value;

use crate::schema::{FieldSpec, SectionSpec, SettingsPath, SettingsSchema};

pub(super) struct SectionSearchText<'a>(pub(super) &'a SectionSpec);

impl SectionSearchText<'_> {
    pub(super) fn build(&self, value: &Value, schema: &SettingsSchema) -> String {
        let mut search = String::new();
        Self::push_search(&mut search, &self.0.id);
        Self::push_search(&mut search, &self.0.title);
        if let Some(description) = self.0.description.as_deref() {
            Self::push_search(&mut search, description);
        }
        Self::push_search(&mut search, &self.0.root_path);
        Self::push_search_value(&mut search, value, &self.0.root_path, schema);
        search
    }

    fn push_search_value(
        search: &mut String,
        value: &Value,
        parent_path: &str,
        schema: &SettingsSchema,
    ) {
        match value {
            Value::Object(object) => {
                for (key, value) in object {
                    let path = match parent_path.is_empty() {
                        true => key.clone(),
                        false => format!("{parent_path}.{key}"),
                    };
                    Self::push_search(search, key);
                    Self::push_search(search, &path);
                    if let Some(spec) = SettingsPath::from(path.as_str()).find_in(&schema.fields) {
                        Self::push_search_spec(search, spec);
                    }
                    Self::push_search_value(search, value, &path, schema);
                }
            }
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    let path = format!("{parent_path}[{index}]");
                    Self::push_search_value(search, item, &path, schema);
                }
            }
            Value::String(value) => Self::push_search(search, value),
            Value::Number(value) => Self::push_search(search, &value.to_string()),
            Value::Bool(value) => Self::push_search(search, &value.to_string()),
            Value::Null => {}
        }
    }

    fn push_search_spec(search: &mut String, spec: &FieldSpec) {
        if let Some(label) = spec.label.as_deref() {
            Self::push_search(search, label);
        }
        if let Some(description) = spec.description.as_deref() {
            Self::push_search(search, description);
        }
        if let Some(hint) = spec.hint.as_deref() {
            Self::push_search(search, hint);
        }
        if let Some(placeholder) = spec.placeholder.as_deref() {
            Self::push_search(search, placeholder);
        }
        for option in &spec.options {
            Self::push_search(search, &option.value);
            Self::push_search(search, &option.label);
        }
    }

    fn push_search(search: &mut String, value: &str) {
        if value.is_empty() {
            return;
        }
        if !search.is_empty() {
            search.push('\n');
        }
        search.push_str(&value.to_lowercase());
    }
}
