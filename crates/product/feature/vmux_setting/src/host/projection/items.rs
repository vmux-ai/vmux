use serde_json::Value;
use vmux_ui::i18n::{Locale, TranslationValue};

use super::SchemaOrder;
use super::chord::ShortcutChordFormatter;
use super::status::TitleLabel;
use crate::host::state::SettingsViewState;
use crate::schema::{SettingsSchema, SettingsSchemaView, WidgetKind};
use crate::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsRenderItem,
    SettingsRenderItemId,
};

pub(crate) struct DefaultLookup<'a>(pub(crate) &'a Value);

impl<'a> DefaultLookup<'a> {
    pub(crate) fn get(&self, path: &str) -> Option<&'a Value> {
        let mut cursor = self.0;
        for segment in path.split('.') {
            if segment.is_empty() {
                return None;
            }
            let mut rest = segment;
            if let Some(bracket) = rest.find('[') {
                let (key, tail) = rest.split_at_checked(bracket)?;
                if !key.is_empty() {
                    cursor = cursor.get(key)?;
                }
                rest = tail;
                while let Some(inner) = rest.strip_prefix('[') {
                    let (idx_str, after) = inner.split_once(']')?;
                    let idx: usize = idx_str.parse().ok()?;
                    cursor = cursor.get(idx)?;
                    rest = after;
                }
                if !rest.is_empty() {
                    return None;
                }
            } else {
                cursor = cursor.get(rest)?;
            }
        }
        Some(cursor)
    }

    pub(super) fn compare(
        defaults: Option<&'a Value>,
        path: &str,
        value: &Value,
    ) -> (bool, Option<String>) {
        let Some(default_value) = defaults.and_then(|root| Self(root).get(path)) else {
            return (false, None);
        };
        let is_modified = default_value != value;
        let display = match default_value {
            Value::String(s) => Some(s.clone()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        (is_modified, display)
    }
}

pub(super) struct FieldProjector<'a> {
    pub(super) schema: &'a SettingsSchema,
    pub(super) locale: &'a Locale,
    pub(super) view: &'a SettingsViewState,
    pub(super) defaults: Option<&'a Value>,
    pub(super) fields_out: &'a mut Vec<SettingsRenderField>,
    pub(super) items_out: &'a mut Vec<SettingsRenderItem>,
}

impl FieldProjector<'_> {
    pub(super) fn project_object(
        &mut self,
        value: &Value,
        parent_path: &str,
    ) -> Vec<SettingsRenderFieldId> {
        let Some(object) = value.as_object() else {
            return Vec::new();
        };
        let mut fields = Vec::new();
        for key in SchemaOrder(self.schema).ordered_keys(object, parent_path) {
            if let Some(field) = self.project_field(&key, &object[&key], parent_path) {
                fields.push(field);
            }
        }
        fields
    }

    fn project_field(
        &mut self,
        name: &str,
        value: &Value,
        parent_path: &str,
    ) -> Option<SettingsRenderFieldId> {
        let path = if parent_path.is_empty() {
            name.to_string()
        } else {
            format!("{parent_path}.{name}")
        };
        let spec = SettingsSchemaView(self.schema)
            .field(&path)
            .cloned()
            .unwrap_or_default();
        if spec.omit {
            return None;
        }
        let label = spec
            .label
            .clone()
            .unwrap_or_else(|| TitleLabel(name).format());
        let drafts = &self.view.drafts;
        let kind = match (spec.widget, value) {
            (Some(WidgetKind::Select), _) => SettingsRenderFieldKind::Select {
                value: value.as_str().unwrap_or_default().to_string(),
                options: spec.options.clone(),
            },
            (Some(WidgetKind::LeaderKbd), _) => SettingsRenderFieldKind::Chord {
                text: ShortcutChordFormatter(self.locale).chord_combo(value),
            },
            (Some(WidgetKind::BindingsList), _) => SettingsRenderFieldKind::Bindings {
                rows: value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, b)| ShortcutChordFormatter(self.locale).project_binding_row(i, b))
                    .collect(),
            },
            (None, Value::Bool(v)) => SettingsRenderFieldKind::Toggle { value: *v },
            (None, Value::Number(v)) if v.is_u64() => SettingsRenderFieldKind::Integer {
                value: drafts.get(&path).cloned().unwrap_or_else(|| v.to_string()),
            },
            (None, Value::Number(v)) => SettingsRenderFieldKind::Number {
                value: drafts.get(&path).cloned().unwrap_or_else(|| v.to_string()),
                step: spec.step.unwrap_or(1.0),
            },
            (None, Value::String(v)) => SettingsRenderFieldKind::Text {
                value: drafts.get(&path).cloned().unwrap_or_else(|| v.clone()),
                placeholder: spec.placeholder.clone(),
            },
            (None, Value::Object(_)) => SettingsRenderFieldKind::Group {
                fields: self.project_object(value, &path),
            },
            (None, Value::Array(items)) => SettingsRenderFieldKind::Array {
                items: ItemProjector(self).project(items, &path),
            },
            (None, Value::Null) => NullFieldKind(&spec).project(&path, drafts)?,
        };
        Some(ItemProjector(self).finish_field(path, label, spec, value, kind))
    }
}

struct NullFieldKind<'a>(&'a crate::schema::FieldSpec);

impl NullFieldKind<'_> {
    fn project(
        self,
        path: &str,
        drafts: &std::collections::HashMap<String, String>,
    ) -> Option<SettingsRenderFieldKind> {
        let spec = self.0;
        let declared = spec.label.is_some()
            || spec.description.is_some()
            || spec.hint.is_some()
            || spec.placeholder.is_some()
            || spec.min.is_some()
            || spec.max.is_some()
            || spec.step.is_some();
        if !declared {
            return None;
        }
        if spec.min.is_some() || spec.max.is_some() || spec.step.is_some() {
            Some(SettingsRenderFieldKind::Integer {
                value: drafts.get(path).cloned().unwrap_or_default(),
            })
        } else if path.ends_with(".visible") {
            Some(SettingsRenderFieldKind::Toggle { value: false })
        } else {
            Some(SettingsRenderFieldKind::Text {
                value: drafts.get(path).cloned().unwrap_or_default(),
                placeholder: spec.placeholder.clone(),
            })
        }
    }
}

pub(super) struct ItemProjector<'a, 'b>(pub(super) &'a mut FieldProjector<'b>);

impl ItemProjector<'_, '_> {
    fn finish_field(
        &mut self,
        path: String,
        label: String,
        spec: crate::schema::FieldSpec,
        value: &Value,
        kind: SettingsRenderFieldKind,
    ) -> SettingsRenderFieldId {
        let resettable = !matches!(
            kind,
            SettingsRenderFieldKind::Group { .. }
                | SettingsRenderFieldKind::Array { .. }
                | SettingsRenderFieldKind::Bindings { .. }
                | SettingsRenderFieldKind::UpdateCheck { .. }
        );
        let (is_modified, default_display) = if resettable {
            DefaultLookup::compare(self.0.defaults, &path, value)
        } else {
            (false, None)
        };
        self.push_field(SettingsRenderField {
            error: self.0.view.errors.get(&path).cloned(),
            path,
            label,
            description: spec.description,
            hint: spec.hint,
            is_modified,
            default_display,
            min: spec.min,
            max: spec.max,
            unit: spec.unit,
            kind,
        })
    }

    pub(super) fn push_field(&mut self, field: SettingsRenderField) -> SettingsRenderFieldId {
        let id = SettingsRenderFieldId(self.0.fields_out.len() as u32);
        self.0.fields_out.push(field);
        id
    }
    fn project(&mut self, items: &[Value], parent_path: &str) -> Vec<SettingsRenderItemId> {
        if !items.iter().all(Value::is_object) {
            return items
                .iter()
                .map(|item| {
                    self.push_item(SettingsRenderItem::Value {
                        text: item.to_string(),
                    })
                })
                .collect();
        }
        let mut projected = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let title = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    self.0.locale.translate_with(
                        "settings-item-number",
                        &[("number", TranslationValue::Number((index + 1) as i64))],
                    )
                });
            let fields = self
                .0
                .project_object(item, &format!("{parent_path}[{index}]"));
            projected.push(self.push_item(SettingsRenderItem::Object { title, fields }));
        }
        projected
    }

    fn push_item(&mut self, item: SettingsRenderItem) -> SettingsRenderItemId {
        let id = SettingsRenderItemId(self.0.items_out.len() as u32);
        self.0.items_out.push(item);
        id
    }
}
