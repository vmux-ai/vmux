use bevy::prelude::*;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageReady;
use vmux_ui::i18n::Locale;

use super::runtime::SettingsManifest;
use super::state::{Settings, SettingsViewState};
use crate::AppSettings;
use crate::event::{CurrentUpdateCheckStatus, UpdateCheckStatus};
use crate::schema::{SectionSpec, SettingsSchema, WidgetKind};
use crate::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsRenderItem,
    SettingsSection, SettingsUiState,
};

mod chord;
mod items;
mod search;
mod status;

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_status)
            .add_plugins(vmux_ecs::UiStatePlugin::<SettingsUiState>::default())
            .add_systems(
                Update,
                (localize_metadata, project_schema, project_fields, publish).chain(),
            );
    }
}

fn spawn_status(mut commands: Commands) {
    commands.spawn((
        Name::new("Update check status"),
        CurrentUpdateCheckStatus::default(),
    ));
}

#[derive(Component, Default)]
pub(super) struct SettingsRenderProjection(SettingsUiState);

impl SettingsRenderProjection {
    pub(super) fn field(&self, path: &str) -> Option<&SettingsRenderField> {
        self.0.fields.iter().find(|field| field.path == path)
    }

    fn build_state(
        settings: &AppSettings,
        schema: &SettingsSchema,
        status: &UpdateCheckStatus,
        locale: &Locale,
        view: &SettingsViewState,
    ) -> SettingsUiState {
        let Ok(Value::Object(settings)) = serde_json::to_value(settings) else {
            return SettingsUiState::default();
        };
        let mut fields = Vec::new();
        let mut items = Vec::new();
        let mut sections = Self::project_sections(
            &settings,
            schema,
            status,
            locale,
            &view.drafts,
            &mut fields,
            &mut items,
        );
        let query = view.query.trim().to_lowercase();
        if !query.is_empty() {
            sections.retain(|section| section.search_text.contains(&query));
        }
        SettingsUiState {
            query: view.query.clone(),
            sections,
            fields,
            items,
        }
    }

    fn project_sections(
        settings: &Map<String, Value>,
        schema: &SettingsSchema,
        status: &UpdateCheckStatus,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) -> Vec<SettingsSection> {
        let mut sections = Vec::new();
        let mut consumed = HashSet::new();
        for spec in &schema.sections {
            if let Some(section) = Self::project_schema_section(
                spec,
                settings,
                schema,
                status,
                locale,
                drafts,
                &mut consumed,
                fields_out,
                items_out,
            ) {
                sections.push(section);
            }
        }
        Self::append_unclaimed_sections(
            settings,
            schema,
            locale,
            drafts,
            &consumed,
            &mut sections,
            fields_out,
            items_out,
        );
        sections
    }

    #[allow(clippy::too_many_arguments)]
    fn project_schema_section(
        spec: &SectionSpec,
        settings: &Map<String, Value>,
        schema: &SettingsSchema,
        status: &UpdateCheckStatus,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        consumed: &mut HashSet<String>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) -> Option<SettingsSection> {
        let value = if spec.synthetic_keys.is_empty() {
            let value = settings.get(&spec.root_path)?;
            consumed.insert(spec.root_path.clone());
            value.clone()
        } else {
            let mut object = Map::new();
            for key in &spec.synthetic_keys {
                let Some(value) = settings.get(key) else {
                    continue;
                };
                object.insert(key.clone(), value.clone());
                consumed.insert(key.clone());
            }
            if object.is_empty() {
                return None;
            }
            Value::Object(object)
        };
        let search_text = Self::section_search_text(spec, &value, schema);
        let mut visible = value;
        if spec.id == "general"
            && matches!(status, UpdateCheckStatus::Unavailable)
            && let Some(object) = visible.as_object_mut()
        {
            object.remove("auto_update");
            object.remove("update_channel");
        }
        let mut section_fields = Self::project_object_fields(
            &visible,
            &spec.root_path,
            schema,
            locale,
            drafts,
            fields_out,
            items_out,
        );
        if spec.id == "general" {
            section_fields.push(Self::push_field(
                fields_out,
                Self::update_check_field(status, locale),
            ));
        }
        Some(SettingsSection {
            id: spec.id.clone(),
            title: spec.title.clone(),
            description: spec.description.clone(),
            search_text,
            fields: section_fields,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn append_unclaimed_sections(
        settings: &Map<String, Value>,
        schema: &SettingsSchema,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        consumed: &HashSet<String>,
        sections: &mut Vec<SettingsSection>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) {
        let mut extra_scalars = Map::new();
        for (key, value) in settings {
            if consumed.contains(key) {
                continue;
            }
            if value.is_object() {
                let spec = SectionSpec {
                    id: key.clone(),
                    title: Self::title(key),
                    description: None,
                    synthetic_keys: Vec::new(),
                    root_path: key.clone(),
                    order: 0,
                };
                sections.push(SettingsSection {
                    id: spec.id.clone(),
                    title: spec.title.clone(),
                    description: None,
                    search_text: Self::section_search_text(&spec, value, schema),
                    fields: Self::project_object_fields(
                        value, key, schema, locale, drafts, fields_out, items_out,
                    ),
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
            title: locale.translate("settings-other"),
            description: None,
            synthetic_keys: Vec::new(),
            root_path: String::new(),
            order: 0,
        };
        let section = SettingsSection {
            id: spec.id.clone(),
            title: spec.title.clone(),
            description: None,
            search_text: Self::section_search_text(&spec, &value, schema),
            fields: Self::project_object_fields(
                &value, "", schema, locale, drafts, fields_out, items_out,
            ),
        };
        if sections.iter().any(|section| section.id == "general") {
            sections.push(section);
        } else {
            sections.insert(0, section);
        }
    }

    fn project_object_fields(
        value: &Value,
        parent_path: &str,
        schema: &SettingsSchema,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) -> Vec<SettingsRenderFieldId> {
        let Some(object) = value.as_object() else {
            return Vec::new();
        };
        let mut fields = Vec::new();
        for key in schema.ordered_keys(object, parent_path) {
            let Some(field) = Self::project_field(
                &key,
                &object[&key],
                parent_path,
                schema,
                locale,
                drafts,
                fields_out,
                items_out,
            ) else {
                continue;
            };
            fields.push(field);
        }
        fields
    }

    #[allow(clippy::too_many_arguments)]
    fn project_field(
        name: &str,
        value: &Value,
        parent_path: &str,
        schema: &SettingsSchema,
        locale: &Locale,
        drafts: &BTreeMap<String, String>,
        fields_out: &mut Vec<SettingsRenderField>,
        items_out: &mut Vec<SettingsRenderItem>,
    ) -> Option<SettingsRenderFieldId> {
        let path = match parent_path.is_empty() {
            true => name.to_string(),
            false => format!("{parent_path}.{name}"),
        };
        let spec = schema.field(&path).cloned().unwrap_or_default();
        if spec.omit {
            return None;
        }
        let label = spec.label.clone().unwrap_or_else(|| Self::title(name));
        let hint = spec.hint.clone();
        let kind = if let Some(widget) = spec.widget {
            match widget {
                WidgetKind::Select => SettingsRenderFieldKind::Select {
                    value: value.as_str().unwrap_or_default().to_string(),
                    options: spec.options,
                },
                WidgetKind::LeaderKbd => SettingsRenderFieldKind::Chord {
                    text: Self::chord_combo(value, locale),
                },
                WidgetKind::BindingsList => {
                    let mut rows = Vec::new();
                    if let Some(bindings) = value.as_array() {
                        for (index, binding) in bindings.iter().enumerate() {
                            rows.push(Self::project_binding_row(index, binding, locale));
                        }
                    }
                    SettingsRenderFieldKind::Bindings { rows }
                }
            }
        } else {
            match value {
                Value::Bool(value) => SettingsRenderFieldKind::Toggle { value: *value },
                Value::Number(value) if value.is_u64() => SettingsRenderFieldKind::Integer {
                    value: drafts
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| value.to_string()),
                },
                Value::Number(value) => SettingsRenderFieldKind::Number {
                    value: drafts
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| value.to_string()),
                    step: spec.step.unwrap_or(1.0),
                },
                Value::String(value) => SettingsRenderFieldKind::Text {
                    value: drafts.get(&path).cloned().unwrap_or_else(|| value.clone()),
                    placeholder: spec.placeholder,
                },
                Value::Object(_) => SettingsRenderFieldKind::Group {
                    fields: Self::project_object_fields(
                        value, &path, schema, locale, drafts, fields_out, items_out,
                    ),
                },
                Value::Array(items) => SettingsRenderFieldKind::Array {
                    items: Self::project_items(
                        items, &path, schema, locale, drafts, fields_out, items_out,
                    ),
                },
                Value::Null => return None,
            }
        };
        Some(Self::push_field(
            fields_out,
            SettingsRenderField {
                path,
                label,
                hint,
                kind,
            },
        ))
    }
}

fn localize_metadata(
    settings: Res<AppSettings>,
    mut views: Query<&mut PageMetadata, With<Settings>>,
) {
    let locale = Locale::requested(Some(&settings.appearance.locale));
    let title = locale.translate("settings-title");
    for mut metadata in &mut views {
        if metadata.title != title {
            metadata.title.clone_from(&title);
        }
    }
}

fn project_schema(
    settings: Res<AppSettings>,
    manifests: Query<&SettingsManifest, Without<Settings>>,
    changed_manifests: Query<(), Changed<SettingsManifest>>,
    profile: vmux_ecs::profile::CurrentProfile,
    mut views: Query<&mut SettingsSchema, With<Settings>>,
) {
    let added = views.iter_mut().any(|schema| schema.is_added());
    if !settings.is_changed() && changed_manifests.is_empty() && !added {
        return;
    }
    let locale = Locale::requested(Some(&settings.appearance.locale));
    let mut schema = SettingsSchema::default();
    for manifest in &manifests {
        schema.sections.extend(manifest.sections.iter().cloned());
        schema.fields.extend(manifest.fields.iter().cloned());
    }
    schema.sections.sort_by_key(|section| section.order);
    let locales = profile.paths().map(|paths| paths.config().join("locales"));
    crate::driver::SettingsFileIo::load_locale(&locale, locales.as_deref());
    schema.localize(&locale);
    for mut current in &mut views {
        if *current != schema {
            current.clone_from(&schema);
        }
    }
}

fn project_fields(
    settings: Res<AppSettings>,
    status: Single<Ref<CurrentUpdateCheckStatus>>,
    mut views: Query<
        (
            Ref<SettingsSchema>,
            Ref<SettingsViewState>,
            &mut SettingsRenderProjection,
        ),
        With<Settings>,
    >,
) {
    let locale = Locale::requested(Some(&settings.appearance.locale));
    for (schema, view, mut projection) in &mut views {
        if !settings.is_changed()
            && !status.is_changed()
            && !schema.is_changed()
            && !view.is_changed()
            && !projection.0.sections.is_empty()
        {
            continue;
        }
        let next =
            SettingsRenderProjection::build_state(&settings, &schema, &status.0, &locale, &view);
        if projection.0 != next {
            projection.0 = next;
        }
    }
}

fn publish(
    views: Query<(Entity, Ref<PageReady>, Ref<SettingsRenderProjection>), With<Settings>>,
    mut commands: Commands,
) {
    for (entity, ready, projection) in &views {
        if !ready.is_changed() && !projection.is_changed() {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<SettingsUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}

impl SettingsSchema {
    fn ordered_keys(&self, object: &Map<String, Value>, parent_path: &str) -> Vec<String> {
        let order = self
            .field(parent_path)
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
}

#[cfg(test)]
mod projection_tests {
    use super::*;
    use crate::schema::FieldSpec;
    use bevy_cef::prelude::{BinHostEmitEvent, Browsers};
    use vmux_api::{BinEvent, UiState as UiStateContract, UiStateFrame};

    #[derive(Resource, Default)]
    struct Emitted(Vec<SettingsUiState>);

    fn record_settings_state(trigger: On<BinHostEmitEvent>, mut emitted: ResMut<Emitted>) {
        if trigger.event().id() != SettingsUiState::id() {
            return;
        }
        let frame = rkyv::from_bytes::<
            UiStateFrame<SettingsUiState, <SettingsUiState as UiStateContract>::Update>,
            rkyv::rancor::Error,
        >(trigger.event().payload())
        .unwrap();
        let state = match frame {
            UiStateFrame::Snapshot(state) => state,
            UiStateFrame::Updates(updates) => {
                SettingsUiState::from_updates(emitted.0.last().cloned(), updates)
            }
        };
        emitted.0.push(state);
        trigger.event().mark_delivered();
    }

    #[test]
    fn initial_settings_state_projects_typed_fields() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            vmux_cef_bridge::CefUiBridgePlugin,
            ProjectionPlugin,
        ))
        .insert_resource(AppSettings::default())
        .init_resource::<Emitted>()
        .add_observer(record_settings_state);
        let feature =
            vmux_feature::manifest::FeatureManifest::parse(include_str!("../feature.ron"));
        let settings = feature
            .settings::<SettingsManifest>()
            .unwrap()
            .expect("settings manifest");
        app.world_mut().spawn((feature, settings));
        let entity = app
            .world_mut()
            .spawn((
                Settings,
                PageReady,
                PageMetadata {
                    url: "vmux://settings/".to_string(),
                    ..Default::default()
                },
                bevy_cef::prelude::BinIpcSurfaceGeneration(1),
                bevy_cef::prelude::BinIpcNavigationRevision(1),
                bevy_cef::prelude::BinIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: "vmux://settings/",
            owns_subtree: false,
            permissions: &[SettingsUiState::PERMISSION],
        });
        let mut browsers = Browsers::default();
        browsers.set_externally_hosted(entity);
        app.world_mut().insert_non_send(browsers);

        app.update();

        let emitted = &app.world().resource::<Emitted>().0;
        assert_eq!(emitted.len(), 1);
        let general = emitted[0]
            .sections
            .iter()
            .find(|section| section.id == "general")
            .expect("general section");
        let auto_update = general
            .fields
            .iter()
            .filter_map(|field| emitted[0].fields.get(field.0 as usize))
            .find(|field| field.path == "auto_update")
            .expect("auto update field");
        assert!(matches!(
            &auto_update.kind,
            SettingsRenderFieldKind::Toggle { .. }
        ));
        assert!(matches!(
            general
                .fields
                .last()
                .and_then(|field| emitted[0].fields.get(field.0 as usize))
                .map(|field| &field.kind),
            Some(SettingsRenderFieldKind::UpdateCheck { .. })
        ));
    }

    #[test]
    fn feature_manifests_spawn_settings_components_and_compose_the_page_schema() {
        let manifests = [
            include_str!("../feature.ron"),
            include_str!("../../../vmux_acp/src/feature.ron"),
            include_str!("../../../vmux_editor/src/feature.ron"),
            include_str!("../../../vmux_input/src/feature.ron"),
            include_str!("../../../vmux_layout/src/feature.ron"),
            include_str!("../../../vmux_shortcut/src/feature.ron"),
            include_str!("../../../vmux_space/src/feature.ron"),
            include_str!("../../../vmux_terminal/src/feature.ron"),
            include_str!("../../../../product/vmux_browser/src/feature.ron"),
        ];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ProjectionPlugin))
            .insert_resource(AppSettings::default());
        let page = app.world_mut().spawn(Settings).id();
        for source in manifests {
            let feature = vmux_feature::manifest::FeatureManifest::parse(source);
            let settings = feature
                .settings::<SettingsManifest>()
                .unwrap()
                .expect("settings manifest");
            app.world_mut().spawn((feature, settings));
        }

        app.update();

        let mut loaded = app.world_mut().query::<&SettingsManifest>();
        assert_eq!(loaded.iter(app.world()).count(), manifests.len());
        let schema = app
            .world()
            .get::<SettingsSchema>(page)
            .expect("settings page schema");
        let sections = schema
            .sections
            .iter()
            .map(|section| section.id.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            sections,
            [
                "general",
                "appearance",
                "layout",
                "agent",
                "shortcuts",
                "terminal",
                "browser",
                "editor",
                "recording",
                "spaces",
            ]
        );
        let language = schema.field("appearance.locale").expect("language field");
        assert_eq!(language.widget, Some(WidgetKind::Select));
        assert_eq!(language.options.first().unwrap().value, "system");
        assert_eq!(
            schema
                .field("agent.acp[0].command")
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            schema
                .field("spaces.personal.startup_dir")
                .unwrap()
                .label
                .as_deref(),
            Some("Startup directory")
        );
    }

    #[test]
    fn search_projection_includes_nested_schema_and_values() {
        let schema = SettingsSchema {
            sections: vec![SectionSpec {
                id: "agent".into(),
                title: "Agent".into(),
                description: Some("Agent behavior".into()),
                synthetic_keys: Vec::new(),
                root_path: "agent".into(),
                order: 0,
            }],
            fields: vec![FieldSpec {
                path: "agent.acp[].command".into(),
                label: Some("Command".into()),
                ..Default::default()
            }],
        };
        let settings = serde_json::json!({
            "agent": {
                "acp": [
                    {
                        "command": "codex"
                    }
                ]
            }
        });
        let Value::Object(settings) = settings else {
            panic!("object");
        };

        let mut fields_out = Vec::new();
        let mut items_out = Vec::new();
        let sections = SettingsRenderProjection::project_sections(
            &settings,
            &schema,
            &UpdateCheckStatus::Idle,
            &Locale::from("en-US"),
            &BTreeMap::new(),
            &mut fields_out,
            &mut items_out,
        );

        assert!(sections[0].search_text.contains("agent behavior"));
        assert!(sections[0].search_text.contains("command"));
        assert!(sections[0].search_text.contains("codex"));
    }
}
