use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::Map;
#[cfg(test)]
use serde_json::Value;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageReady;
use vmux_ui::i18n::Locale;

use super::state::{Settings, SettingsViewState};
use crate::event::CurrentUpdateCheckStatus;
use crate::runtime::SettingsManifest;
#[cfg(test)]
use crate::schema::SettingsPath;
use crate::schema::{SettingsOptionsSource, SettingsSchema};
use crate::state::{SettingsSelectOption, SettingsUiState};
use crate::{AppearanceSettings, SettingsDefaults, SettingsDocument, SettingsSyncSet};

pub(super) use items::DefaultLookup;
#[cfg(test)]
use sections::SectionProjector;

mod chord;
mod items;
mod search;
mod sections;
mod status;

pub(super) struct ProjectionPlugin;

impl Plugin for ProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_status)
            .add_plugins(vmux_ecs::UiStatePlugin::<SettingsUiState>::default())
            .add_systems(
                Update,
                (localize_metadata, project_schema, project_fields, publish)
                    .chain()
                    .after(SettingsSyncSet::Push),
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
pub(super) struct SettingsRenderProjection(pub(super) SettingsUiState);

fn localize_metadata(
    If(appearance): If<Single<&AppearanceSettings>>,
    mut views: Populated<&mut PageMetadata, With<Settings>>,
) {
    let locale = Locale::requested(Some(&appearance.locale));
    let title = locale.translate("settings-title");
    for mut metadata in &mut views {
        if metadata.title != title {
            metadata.title.clone_from(&title);
        }
    }
}

fn project_schema(
    If(appearance): If<Single<Ref<AppearanceSettings>>>,
    manifests: Query<&SettingsManifest, Without<Settings>>,
    changed_manifests: Query<(), Changed<SettingsManifest>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
    mut views: Populated<&mut SettingsSchema, With<Settings>>,
) {
    let added = views.iter_mut().any(|schema| schema.is_added());
    if !appearance.is_changed() && changed_manifests.is_empty() && !added {
        return;
    }
    let locale = Locale::requested(Some(&appearance.locale));
    let mut schema = SettingsSchema::default();
    for manifest in &manifests {
        schema.sections.extend(manifest.sections.iter().cloned());
        schema.fields.extend(manifest.fields.iter().cloned());
    }
    schema.sections.sort_by_key(|section| section.order);
    if let Some(directory) = profiles
        .single()
        .ok()
        .map(|profile| profile.directories.0.config().join("locales"))
    {
        locale.load_overrides(&directory);
    }
    for section in &mut schema.sections {
        section.title = locale.translate(&section.title);
        if let Some(description) = &mut section.description {
            *description = locale.translate(description);
        }
        if let Some(preview) = &mut section.preview {
            preview.caption_key = locale.translate(&preview.caption_key);
        }
    }
    for field in &mut schema.fields {
        for value in [&mut field.label, &mut field.description, &mut field.hint]
            .into_iter()
            .flatten()
        {
            *value = locale.translate(value);
        }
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
    for mut current in &mut views {
        if *current != schema {
            current.clone_from(&schema);
        }
    }
}

fn project_fields(
    documents: Query<Ref<SettingsDocument>>,
    If(appearance): If<Single<Ref<AppearanceSettings>>>,
    defaults: Query<Ref<SettingsDefaults>>,
    status: Single<Ref<CurrentUpdateCheckStatus>>,
    mut views: Populated<
        (
            Ref<SettingsSchema>,
            Ref<SettingsViewState>,
            &mut SettingsRenderProjection,
        ),
        With<Settings>,
    >,
) {
    let Some(document) = documents.iter().next() else {
        return;
    };
    let locale = Locale::requested(Some(&appearance.locale));
    let defaults = defaults.iter().next();
    let defaults_changed = defaults.as_ref().is_some_and(|d| d.is_changed());
    let fallback = Map::new();
    let baseline = defaults.as_deref().map_or(&fallback, |d| &d.values);
    for (schema, view, mut projection) in &mut views {
        if !document.is_changed()
            && !appearance.is_changed()
            && !defaults_changed
            && !status.is_changed()
            && !schema.is_changed()
            && !view.is_changed()
            && !projection.0.sections.is_empty()
        {
            continue;
        }
        let next = SettingsUiState::from((
            &document.values,
            baseline,
            &*schema,
            &status.0,
            &locale,
            &*view,
        ));
        if projection.0 != next {
            projection.0 = next;
        }
    }
}

fn publish(
    views: Populated<(Entity, Ref<PageReady>, Ref<SettingsRenderProjection>), With<Settings>>,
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

#[cfg(test)]
mod projection_tests {
    use rkyv::rancor::Error as RkyvError;
    use vmux_api::{BinEvent, UiState as UiStateContract, UiStateFrame};
    use vmux_manifest::manifest::FeatureManifest;

    use super::*;
    use crate::schema::{FieldSpec, SectionSpec, WidgetKind};
    use crate::state::SettingsRenderFieldKind;

    #[derive(Resource, Default)]
    struct Emitted(Vec<SettingsUiState>);

    fn record_settings_state(trigger: On<vmux_ecs::UiEmitEvent>, mut emitted: ResMut<Emitted>) {
        if trigger.event().id != SettingsUiState::id() {
            return;
        }
        let frame = rkyv::from_bytes::<
            UiStateFrame<SettingsUiState, <SettingsUiState as UiStateContract>::Update>,
            RkyvError,
        >(trigger.event().payload.as_ref())
        .unwrap();
        let state = match frame {
            UiStateFrame::Snapshot(state) => state,
            UiStateFrame::Updates(updates) => {
                SettingsUiState::from_updates(emitted.0.last().cloned(), updates)
            }
        };
        emitted.0.push(state);
        trigger.event().receipt.mark_delivered();
    }

    #[test]
    fn initial_settings_state_projects_typed_fields() {
        let mut app = App::new();
        let mut values = Map::new();
        values.insert("auto_update".to_string(), serde_json::json!(true));
        values.insert("update_channel".to_string(), serde_json::json!("stable"));
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), ProjectionPlugin))
            .init_resource::<Emitted>()
            .add_observer(record_settings_state);
        app.world_mut().spawn((
            SettingsDocument {
                values,
                ..Default::default()
            },
            AppearanceSettings::default(),
        ));
        let feature = FeatureManifest::parse(include_str!("../vmux.ron"));
        let settings = feature
            .settings
            .parse::<SettingsManifest>()
            .unwrap()
            .expect("settings manifest");
        app.world_mut().spawn((feature, settings));
        app.world_mut().spawn((
            Settings,
            PageReady,
            PageMetadata {
                url: "vmux://settings/".to_string(),
                ..Default::default()
            },
            vmux_ecs::UiIpcGeneration(1),
            vmux_ecs::UiIpcNavigationRevision(1),
            vmux_ecs::UiIpcEpoch(1),
            vmux_ecs::UiIpcReady,
        ));
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: "vmux://settings/",
            owns_subtree: false,
            permissions: &[SettingsUiState::PERMISSION],
        });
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
            include_str!("../vmux.ron"),
            include_str!("../../../vmux_agent/src/vmux.ron"),
            include_str!("../../../vmux_editor/src/vmux.ron"),
            include_str!("../../../vmux_input/src/vmux.ron"),
            include_str!("../../../vmux_layout/src/vmux.ron"),
            include_str!("../../../vmux_shortcut/src/vmux.ron"),
            include_str!("../../../vmux_space/src/vmux.ron"),
            include_str!("../../../vmux_terminal/src/vmux.ron"),
            include_str!("../../../vmux_browser/src/vmux.ron"),
        ];
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), ProjectionPlugin));
        app.world_mut()
            .spawn((SettingsDocument::default(), AppearanceSettings::default()));
        let page = app.world_mut().spawn(Settings).id();
        for source in manifests {
            let feature = FeatureManifest::parse(source);
            let settings = feature
                .settings
                .parse::<SettingsManifest>()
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
        let language =
            Option::<&FieldSpec>::from(SettingsPath("appearance.locale", &schema.fields))
                .expect("language field");
        assert_eq!(language.widget, Some(WidgetKind::Select));
        assert_eq!(language.options.first().unwrap().value, "system");
        assert_eq!(
            Option::<&FieldSpec>::from(SettingsPath("agent.acp[0].command", &schema.fields))
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            Option::<&FieldSpec>::from(SettingsPath("spaces.personal.startup_dir", &schema.fields))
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
                preview: None,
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

        let view = SettingsViewState::default();
        let locale = Locale::from("en-US");
        let mut projector = SectionProjector {
            settings: &settings,
            schema: &schema,
            status: &crate::event::UpdateCheckStatus::Idle,
            locale: &locale,
            view: &view,
            defaults: None,
            fields_out: Vec::new(),
            items_out: Vec::new(),
        };
        let sections = Vec::from(&mut projector);

        assert!(sections[0].search_text.contains("agent behavior"));
        assert!(sections[0].search_text.contains("command"));
        assert!(sections[0].search_text.contains("codex"));
    }
}
