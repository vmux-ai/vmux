use serde_json::{Map, Value};
use std::collections::HashSet;
use vmux_ui::i18n::Locale;

use super::SettingsRenderProjection;
use super::items::{FieldProjector, ItemProjector};
use crate::AppSettings;
use crate::event::UpdateCheckStatus;
use crate::host::state::SettingsViewState;
use crate::schema::{SectionSpec, SettingsSchema};
use crate::state::{
    SettingsRenderField, SettingsRenderItem, SettingsSection, SettingsSectionPreview,
    SettingsUiState,
};

const MEDIA_BASE_URL: &str = "https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev";

impl From<(&crate::schema::SettingsPreviewSpec, &str)> for SettingsSectionPreview {
    fn from((spec, title): (&crate::schema::SettingsPreviewSpec, &str)) -> Self {
        Self {
            slug: spec.demo_slug.clone(),
            video_url: spec
                .video_url
                .clone()
                .unwrap_or_else(|| format!("{MEDIA_BASE_URL}/demos/{}.mp4", spec.demo_slug)),
            poster_url: spec
                .poster_url
                .clone()
                .unwrap_or_else(|| format!("{MEDIA_BASE_URL}/demos/{}.jpg", spec.demo_slug)),
            title: title.to_string(),
            caption: spec.caption_key.clone(),
        }
    }
}

pub(super) struct SectionProjector<'a> {
    pub(super) settings: &'a Map<String, Value>,
    pub(super) schema: &'a SettingsSchema,
    pub(super) status: &'a UpdateCheckStatus,
    pub(super) locale: &'a Locale,
    pub(super) view: &'a SettingsViewState,
    pub(super) defaults: Option<&'a Value>,
    pub(super) fields_out: Vec<SettingsRenderField>,
    pub(super) items_out: Vec<SettingsRenderItem>,
}

impl<'a> SectionProjector<'a> {
    pub(super) fn build_state(
        settings: &AppSettings,
        schema: &SettingsSchema,
        status: &UpdateCheckStatus,
        locale: &Locale,
        view: &SettingsViewState,
    ) -> SettingsUiState {
        let Ok(Value::Object(map)) = serde_json::to_value(settings) else {
            return SettingsUiState::default();
        };
        let defaults = serde_json::to_value(AppSettings::default()).ok();
        let mut projector = SectionProjector {
            settings: &map,
            schema,
            status,
            locale,
            view,
            defaults: defaults.as_ref(),
            fields_out: Vec::new(),
            items_out: Vec::new(),
        };
        let mut sections = projector.project_sections();
        let query = view.query.trim().to_lowercase();
        if !query.is_empty() {
            sections.retain(|section| section.search_text.contains(&query));
        }
        SettingsUiState {
            query: view.query.clone(),
            sections,
            fields: projector.fields_out,
            items: projector.items_out,
        }
    }

    pub(super) fn project_sections(&mut self) -> Vec<SettingsSection> {
        let mut sections = Vec::new();
        let mut consumed = HashSet::new();
        for spec in &self.schema.sections {
            if let Some(section) = self.project_schema_section(spec, &mut consumed) {
                sections.push(section);
            }
        }
        UnclaimedSections(self).append(&consumed, &mut sections);
        sections
    }

    fn project_schema_section(
        &mut self,
        spec: &SectionSpec,
        consumed: &mut HashSet<String>,
    ) -> Option<SettingsSection> {
        let mut visible = UnclaimedSections(self).extract_section_value(spec, consumed)?;
        let search_text =
            SettingsRenderProjection::section_search_text(spec, &visible, self.schema);
        if spec.id == "general"
            && matches!(self.status, UpdateCheckStatus::Unavailable)
            && let Some(object) = visible.as_object_mut()
        {
            object.remove("auto_update");
            object.remove("update_channel");
        }
        let mut fields = self.projector().project_object(&visible, &spec.root_path);
        if spec.id == "general" {
            let update = SettingsRenderProjection::update_check_field(self.status, self.locale);
            let mut projector = self.projector();
            fields.push(ItemProjector(&mut projector).push_field(update));
        }
        Some(SettingsSection {
            id: spec.id.clone(),
            title: spec.title.clone(),
            description: spec.description.clone(),
            preview: spec
                .preview
                .as_ref()
                .map(|p| SettingsSectionPreview::from((p, spec.title.as_str()))),
            search_text,
            fields,
        })
    }

    fn projector(&mut self) -> FieldProjector<'_> {
        FieldProjector {
            schema: self.schema,
            locale: self.locale,
            view: self.view,
            defaults: self.defaults,
            fields_out: &mut self.fields_out,
            items_out: &mut self.items_out,
        }
    }
}

struct UnclaimedSections<'a, 'b>(&'a mut SectionProjector<'b>);

impl UnclaimedSections<'_, '_> {
    fn extract_section_value(
        &self,
        spec: &SectionSpec,
        consumed: &mut HashSet<String>,
    ) -> Option<Value> {
        if spec.synthetic_keys.is_empty() {
            let value = self.0.settings.get(&spec.root_path)?.clone();
            consumed.insert(spec.root_path.clone());
            return Some(value);
        }
        let mut object = Map::new();
        for key in &spec.synthetic_keys {
            if let Some(value) = self.0.settings.get(key) {
                object.insert(key.clone(), value.clone());
                consumed.insert(key.clone());
            }
        }
        (!object.is_empty()).then_some(Value::Object(object))
    }

    fn append(&mut self, consumed: &HashSet<String>, sections: &mut Vec<SettingsSection>) {
        let mut extra_scalars = Map::new();
        for (key, value) in self.0.settings {
            if consumed.contains(key) {
                continue;
            }
            if value.is_object() {
                let spec = SectionSpec {
                    id: key.clone(),
                    title: SettingsRenderProjection::title(key),
                    description: None,
                    preview: None,
                    synthetic_keys: Vec::new(),
                    root_path: key.clone(),
                    order: 0,
                };
                let search_text =
                    SettingsRenderProjection::section_search_text(&spec, value, self.0.schema);
                let fields = self.0.projector().project_object(value, key);
                sections.push(SettingsSection {
                    id: spec.id,
                    title: spec.title,
                    description: None,
                    preview: None,
                    search_text,
                    fields,
                });
            } else {
                extra_scalars.insert(key.clone(), value.clone());
            }
        }
        if extra_scalars.is_empty() {
            return;
        }
        let value = Value::Object(extra_scalars);
        let spec = SectionSpec {
            id: "general-extra".to_string(),
            title: self.0.locale.translate("settings-other"),
            description: None,
            preview: None,
            synthetic_keys: Vec::new(),
            root_path: String::new(),
            order: 0,
        };
        let search_text =
            SettingsRenderProjection::section_search_text(&spec, &value, self.0.schema);
        let fields = self.0.projector().project_object(&value, "");
        let section = SettingsSection {
            id: spec.id,
            title: spec.title,
            description: None,
            preview: None,
            search_text,
            fields,
        };
        if sections.iter().any(|section| section.id == "general") {
            sections.push(section);
        } else {
            sections.insert(0, section);
        }
    }
}
