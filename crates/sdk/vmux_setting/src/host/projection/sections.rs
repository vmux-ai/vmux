use serde_json::{Map, Value};
use std::collections::HashSet;
use vmux_i18n::{Locale, LocalizedText};

use super::items::{FieldProjector, ProjectedObjectFields};
use super::search::SectionSearchText;
use super::status::{TitleLabel, UpdateStatusField};
use crate::event::UpdateCheckStatus;
use crate::host::state::SettingsViewState;
use crate::schema::{SectionSpec, SettingsPreviewSpec, SettingsSchema};
use crate::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderItem, SettingsSection,
    SettingsSectionPreview, SettingsUiState,
};

const MEDIA_BASE_URL: &str = "https://pub-0da304c6d0ce4c7eab8b222e091dfa09.r2.dev";

impl From<(&SettingsPreviewSpec, &str)> for SettingsSectionPreview {
    fn from((spec, title): (&SettingsPreviewSpec, &str)) -> Self {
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

impl
    From<(
        &Map<String, Value>,
        &Map<String, Value>,
        &SettingsSchema,
        &UpdateCheckStatus,
        &Locale,
        &SettingsViewState,
    )> for SettingsUiState
{
    fn from(
        (settings, baseline, schema, status, locale, view): (
            &Map<String, Value>,
            &Map<String, Value>,
            &SettingsSchema,
            &UpdateCheckStatus,
            &Locale,
            &SettingsViewState,
        ),
    ) -> Self {
        let defaults = Value::Object(baseline.clone());
        let mut projector = SectionProjector {
            settings,
            schema,
            status,
            locale,
            view,
            defaults: Some(&defaults),
            fields_out: Vec::new(),
            items_out: Vec::new(),
        };
        let mut sections = Vec::from(&mut projector);
        let query = view.query.trim().to_lowercase();
        if !query.is_empty() {
            sections.retain(|section| section.search_text.contains(&query));
        }
        Self {
            query: view.query.clone(),
            sections,
            fields: projector.fields_out,
            items: projector.items_out,
        }
    }
}

impl From<&mut SectionProjector<'_>> for Vec<SettingsSection> {
    fn from(projector: &mut SectionProjector<'_>) -> Self {
        let mut sections = Vec::new();
        let mut consumed = HashSet::new();
        for spec in &projector.schema.sections {
            if let Some(section) =
                SchemaSectionProjection::from((&mut *projector, spec, &mut consumed)).0
            {
                sections.push(section);
            }
        }
        sections.extend(UnclaimedSectionList::from((projector, &consumed)).0);
        sections
    }
}

struct SchemaSectionProjection(Option<SettingsSection>);

impl
    From<(
        &mut SectionProjector<'_>,
        &SectionSpec,
        &mut HashSet<String>,
    )> for SchemaSectionProjection
{
    fn from(
        (projector, spec, consumed): (
            &mut SectionProjector<'_>,
            &SectionSpec,
            &mut HashSet<String>,
        ),
    ) -> Self {
        let mut visible = if spec.synthetic_keys.is_empty() {
            let Some(value) = projector.settings.get(&spec.root_path).cloned() else {
                return Self(None);
            };
            consumed.insert(spec.root_path.clone());
            value
        } else {
            let mut object = Map::new();
            for key in &spec.synthetic_keys {
                if let Some(value) = projector.settings.get(key) {
                    object.insert(key.clone(), value.clone());
                    consumed.insert(key.clone());
                }
            }
            if object.is_empty() {
                return Self(None);
            }
            Value::Object(object)
        };
        let search_text = SectionSearchText::from((spec, &visible, projector.schema)).0;
        if spec.id == "general"
            && matches!(projector.status, UpdateCheckStatus::Unavailable)
            && let Some(object) = visible.as_object_mut()
        {
            object.remove("auto_update");
            object.remove("update_channel");
        }
        let mut field_projector = FieldProjector {
            schema: projector.schema,
            locale: projector.locale,
            view: projector.view,
            defaults: projector.defaults,
            fields_out: &mut projector.fields_out,
            items_out: &mut projector.items_out,
        };
        let mut fields =
            ProjectedObjectFields::from((&mut field_projector, &visible, spec.root_path.as_str()))
                .0;
        if spec.id == "general" && !matches!(projector.status, UpdateCheckStatus::Unavailable) {
            let update = UpdateStatusField::from((projector.status, projector.locale)).0;
            let id = SettingsRenderFieldId(projector.fields_out.len() as u32);
            projector.fields_out.push(update);
            fields.push(id);
        }
        if fields.is_empty() {
            return Self(None);
        }
        Self(Some(SettingsSection {
            id: spec.id.clone(),
            title: spec.title.clone(),
            description: spec.description.clone(),
            preview: spec
                .preview
                .as_ref()
                .map(|p| SettingsSectionPreview::from((p, spec.title.as_str()))),
            search_text,
            fields,
        }))
    }
}

struct UnclaimedSectionList(Vec<SettingsSection>);

impl From<(&mut SectionProjector<'_>, &HashSet<String>)> for UnclaimedSectionList {
    fn from((projector, consumed): (&mut SectionProjector<'_>, &HashSet<String>)) -> Self {
        let mut sections = Vec::new();
        let mut extra_scalars = Map::new();
        for (key, value) in projector.settings {
            if consumed.contains(key) {
                continue;
            }
            if value.is_object() {
                let spec = SectionSpec {
                    id: key.clone(),
                    title: TitleLabel::from(key.as_str()).0,
                    description: None,
                    preview: None,
                    synthetic_keys: Vec::new(),
                    root_path: key.clone(),
                    order: 0,
                };
                let search_text = SectionSearchText::from((&spec, value, projector.schema)).0;
                let mut field_projector = FieldProjector {
                    schema: projector.schema,
                    locale: projector.locale,
                    view: projector.view,
                    defaults: projector.defaults,
                    fields_out: &mut projector.fields_out,
                    items_out: &mut projector.items_out,
                };
                let fields =
                    ProjectedObjectFields::from((&mut field_projector, value, key.as_str())).0;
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
            return Self(sections);
        }
        let value = Value::Object(extra_scalars);
        let spec = SectionSpec {
            id: "general-extra".to_string(),
            title: String::from(LocalizedText(projector.locale, "settings-other")),
            description: None,
            preview: None,
            synthetic_keys: Vec::new(),
            root_path: String::new(),
            order: 0,
        };
        let search_text = SectionSearchText::from((&spec, &value, projector.schema)).0;
        let mut field_projector = FieldProjector {
            schema: projector.schema,
            locale: projector.locale,
            view: projector.view,
            defaults: projector.defaults,
            fields_out: &mut projector.fields_out,
            items_out: &mut projector.items_out,
        };
        let fields = ProjectedObjectFields::from((&mut field_projector, &value, "")).0;
        sections.push(SettingsSection {
            id: spec.id,
            title: spec.title,
            description: None,
            preview: None,
            search_text,
            fields,
        });
        Self(sections)
    }
}
