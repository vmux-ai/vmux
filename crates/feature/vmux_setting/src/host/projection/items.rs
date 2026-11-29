use serde_json::Value;
use std::collections::BTreeMap;
use vmux_ui::i18n::{Locale, TranslationValue};

use super::SettingsRenderProjection;
use crate::schema::SettingsSchema;
use crate::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderItem, SettingsRenderItemId,
};

impl SettingsRenderProjection {
    pub(super) fn project_items(
        items: &[Value],
        parent_path: &str,
        schema: &SettingsSchema,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) -> Vec<SettingsRenderItemId> {
        if !items.iter().all(Value::is_object) {
            let mut projected = Vec::with_capacity(items.len());
            for item in items {
                projected.push(Self::push_item(
                    items_out,
                    SettingsRenderItem::Value {
                        text: item.to_string(),
                    },
                ));
            }
            return projected;
        }
        let mut projected = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let title = item
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    locale.translate_with(
                        "settings-item-number",
                        &[("number", TranslationValue::Number((index + 1) as i64))],
                    )
                });
            let fields = Self::project_object_fields(
                item,
                &format!("{parent_path}[{index}]"),
                schema,
                locale,
                drafts,
                fields_out,
                items_out,
            );
            projected.push(Self::push_item(
                items_out,
                SettingsRenderItem::Object { title, fields },
            ));
        }
        projected
    }

    pub(super) fn push_field(
        fields_out: &mut Vec<SettingsRenderField>,
        field: SettingsRenderField,
    ) -> SettingsRenderFieldId {
        let id = SettingsRenderFieldId(fields_out.len() as u32);
        fields_out.push(field);
        id
    }

    fn push_item(
        items_out: &mut Vec<SettingsRenderItem>,
        item: SettingsRenderItem,
    ) -> SettingsRenderItemId {
        let id = SettingsRenderItemId(items_out.len() as u32);
        items_out.push(item);
        id
    }
}
