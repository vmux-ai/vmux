use serde_json::Value;
use vmux_i18n::{FormattedText, Locale, TranslationValue};

use super::chord::ChordComboText;
use super::status::TitleLabel;
use crate::host::state::SettingsViewState;
use crate::schema::{FieldSpec, SettingsPath, SettingsSchema, WidgetKind};
use crate::state::{
    SettingsBindingRow, SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind,
    SettingsRenderItem, SettingsRenderItemId,
};

pub(crate) struct DefaultLookup<'a>(pub(crate) &'a Value, pub(crate) &'a str);

impl<'a> From<DefaultLookup<'a>> for Option<&'a Value> {
    fn from(lookup: DefaultLookup<'a>) -> Self {
        let mut cursor = lookup.0;
        for segment in lookup.1.split('.') {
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
}

pub(super) struct FieldProjector<'a> {
    pub(super) schema: &'a SettingsSchema,
    pub(super) locale: &'a Locale,
    pub(super) view: &'a SettingsViewState,
    pub(super) defaults: Option<&'a Value>,
    pub(super) fields_out: &'a mut Vec<SettingsRenderField>,
    pub(super) items_out: &'a mut Vec<SettingsRenderItem>,
}

pub(super) struct ProjectedObjectFields(pub(super) Vec<SettingsRenderFieldId>);

impl From<(&mut FieldProjector<'_>, &Value, &str)> for ProjectedObjectFields {
    fn from((projector, value, parent_path): (&mut FieldProjector<'_>, &Value, &str)) -> Self {
        let Some(object) = value.as_object() else {
            return Self(Vec::new());
        };
        let order = Option::<&FieldSpec>::from(SettingsPath(parent_path, &projector.schema.fields))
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
        let mut fields = Vec::new();
        for key in keys {
            if let Some(field) =
                ProjectedField::from((&mut *projector, key.as_str(), &object[&key], parent_path)).0
            {
                fields.push(field);
            }
        }
        Self(fields)
    }
}

struct ProjectedField(Option<SettingsRenderFieldId>);

impl From<(&mut FieldProjector<'_>, &str, &Value, &str)> for ProjectedField {
    fn from(
        (projector, name, value, parent_path): (&mut FieldProjector<'_>, &str, &Value, &str),
    ) -> Self {
        let path = if parent_path.is_empty() {
            name.to_string()
        } else {
            format!("{parent_path}.{name}")
        };
        let spec =
            Option::<&FieldSpec>::from(SettingsPath(path.as_str(), &projector.schema.fields))
                .cloned()
                .unwrap_or_default();
        if spec.omit {
            return Self(None);
        }
        let label = spec
            .label
            .clone()
            .unwrap_or_else(|| TitleLabel::from(name).0);
        let drafts = &projector.view.drafts;
        let kind = match (spec.widget, value) {
            (Some(WidgetKind::Select), _) => SettingsRenderFieldKind::Select {
                value: value.as_str().unwrap_or_default().to_string(),
                options: spec.options.clone(),
            },
            (Some(WidgetKind::LeaderKbd), _) => SettingsRenderFieldKind::Chord {
                text: ChordComboText::from((projector.locale, value)).0,
            },
            (Some(WidgetKind::BindingsList), _) => SettingsRenderFieldKind::Bindings {
                rows: value
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .map(|(i, b)| SettingsBindingRow::from((projector.locale, i, b)))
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
                fields: ProjectedObjectFields::from((&mut *projector, value, path.as_str())).0,
            },
            (None, Value::Array(items)) => SettingsRenderFieldKind::Array {
                items: ProjectedItems::from((&mut *projector, items.as_slice(), path.as_str())).0,
            },
            (None, Value::Null) => {
                let Some(kind) = NullFieldProjection::from((
                    &spec,
                    path.as_str(),
                    drafts.get(&path).map(String::as_str),
                ))
                .0
                else {
                    return Self(None);
                };
                kind
            }
        };
        Self(Some(
            FinishedField::from((projector, path, label, spec, value, kind)).0,
        ))
    }
}

struct NullFieldProjection(Option<SettingsRenderFieldKind>);

impl From<(&FieldSpec, &str, Option<&str>)> for NullFieldProjection {
    fn from((spec, path, draft): (&FieldSpec, &str, Option<&str>)) -> Self {
        let declared = spec.label.is_some()
            || spec.description.is_some()
            || spec.hint.is_some()
            || spec.placeholder.is_some()
            || spec.min.is_some()
            || spec.max.is_some()
            || spec.step.is_some();
        if !declared {
            return Self(None);
        }
        let kind = if spec.min.is_some() || spec.max.is_some() || spec.step.is_some() {
            SettingsRenderFieldKind::Integer {
                value: draft.unwrap_or_default().to_string(),
            }
        } else if path.ends_with(".visible") {
            SettingsRenderFieldKind::Toggle { value: false }
        } else {
            SettingsRenderFieldKind::Text {
                value: draft.unwrap_or_default().to_string(),
                placeholder: spec.placeholder.clone(),
            }
        };
        Self(Some(kind))
    }
}

struct FinishedField(SettingsRenderFieldId);

impl
    From<(
        &mut FieldProjector<'_>,
        String,
        String,
        FieldSpec,
        &Value,
        SettingsRenderFieldKind,
    )> for FinishedField
{
    fn from(
        (projector, path, label, spec, value, kind): (
            &mut FieldProjector<'_>,
            String,
            String,
            FieldSpec,
            &Value,
            SettingsRenderFieldKind,
        ),
    ) -> Self {
        let resettable = !matches!(
            kind,
            SettingsRenderFieldKind::Group { .. }
                | SettingsRenderFieldKind::Array { .. }
                | SettingsRenderFieldKind::Bindings { .. }
                | SettingsRenderFieldKind::UpdateCheck { .. }
        );
        let (is_modified, default_display) = if resettable {
            match projector
                .defaults
                .and_then(|root| Option::<&Value>::from(DefaultLookup(root, &path)))
            {
                Some(default_value) => {
                    let display = match default_value {
                        Value::String(s) => Some(s.clone()),
                        Value::Bool(b) => Some(b.to_string()),
                        Value::Number(n) => Some(n.to_string()),
                        _ => None,
                    };
                    (default_value != value, display)
                }
                None => (false, None),
            }
        } else {
            (false, None)
        };
        let id = SettingsRenderFieldId(projector.fields_out.len() as u32);
        projector.fields_out.push(SettingsRenderField {
            error: projector.view.errors.get(&path).cloned(),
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
        });
        Self(id)
    }
}

struct ProjectedItems(Vec<SettingsRenderItemId>);

impl From<(&mut FieldProjector<'_>, &[Value], &str)> for ProjectedItems {
    fn from((projector, items, parent_path): (&mut FieldProjector<'_>, &[Value], &str)) -> Self {
        if !items.iter().all(Value::is_object) {
            let mut projected = Vec::with_capacity(items.len());
            for item in items {
                let id = SettingsRenderItemId(projector.items_out.len() as u32);
                projector.items_out.push(SettingsRenderItem::Value {
                    text: item.to_string(),
                });
                projected.push(id);
            }
            return Self(projected);
        }
        let mut projected = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let title = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    String::from(FormattedText(
                        projector.locale,
                        "settings-item-number",
                        &[("number", TranslationValue::Number((index + 1) as i64))],
                    ))
                });
            let item_path = format!("{parent_path}[{index}]");
            let fields = ProjectedObjectFields::from((&mut *projector, item, item_path.as_str())).0;
            let id = SettingsRenderItemId(projector.items_out.len() as u32);
            projector
                .items_out
                .push(SettingsRenderItem::Object { title, fields });
            projected.push(id);
        }
        Self(projected)
    }
}
