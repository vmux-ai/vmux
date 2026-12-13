use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::{Map, Value};
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageReady;
use vmux_ui::i18n::Locale;

use super::runtime::SettingsManifest;
use super::state::{Settings, SettingsViewState};
use crate::AppSettings;
use crate::event::CurrentUpdateCheckStatus;
use crate::schema::{SettingsSchema, SettingsSchemaMut, SettingsSchemaView};
use crate::state::SettingsUiState;

pub(super) use items::DefaultLookup;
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
pub(super) struct SettingsRenderProjection(pub(super) SettingsUiState);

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
    if let Some(directory) = profile.paths().map(|paths| paths.config().join("locales")) {
        locale.load_overrides(&directory);
    }
    SettingsSchemaMut(&mut schema).localize(&locale);
    for mut current in &mut views {
        if *current != schema {
            current.clone_from(&schema);
        }
    }
}

fn project_fields(
    settings: Res<AppSettings>,
    defaults: Option<Res<crate::core::runtime::SettingsDefaults>>,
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
    let defaults_changed = defaults.as_ref().is_some_and(|d| d.is_changed());
    let fallback = AppSettings::default();
    let baseline = defaults.as_deref().map_or(&fallback, |d| &d.0);
    for (schema, view, mut projection) in &mut views {
        if !settings.is_changed()
            && !defaults_changed
            && !status.is_changed()
            && !schema.is_changed()
            && !view.is_changed()
            && !projection.0.sections.is_empty()
        {
            continue;
        }
        let next =
            SectionProjector::build_state(&settings, baseline, &schema, &status.0, &locale, &view);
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

pub(super) struct SchemaOrder<'a>(pub(super) &'a SettingsSchema);

impl SchemaOrder<'_> {
    pub(super) fn ordered_keys(
        &self,
        object: &Map<String, Value>,
        parent_path: &str,
    ) -> Vec<String> {
        let order = SettingsSchemaView(self.0)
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
    use crate::schema::{FieldSpec, SectionSpec, WidgetKind};
    use crate::state::SettingsRenderFieldKind;
    use bevy_cef::prelude::Browsers;
    use vmux_api::{BinEvent, UiState as UiStateContract, UiStateFrame};

    #[derive(Resource, Default)]
    struct Emitted(Vec<SettingsUiState>);

    fn record_settings_state(trigger: On<vmux_ecs::UiEmitEvent>, mut emitted: ResMut<Emitted>) {
        if trigger.event().id != SettingsUiState::id() {
            return;
        }
        let frame = rkyv::from_bytes::<
            UiStateFrame<SettingsUiState, <SettingsUiState as UiStateContract>::Update>,
            rkyv::rancor::Error,
        >(vmux_ecs::UiEmitEventOps(trigger.event()).payload())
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
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), ProjectionPlugin))
            .insert_resource(AppSettings::default())
            .init_resource::<Emitted>()
            .add_observer(record_settings_state);
        let feature =
            vmux_feature::manifest::FeatureManifest::parse(include_str!("../feature.ron"));
        let settings = vmux_feature::manifest::FeatureManifestOps(&feature)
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
                vmux_ecs::UiIpcGeneration(1),
                vmux_ecs::UiIpcNavigationRevision(1),
                vmux_ecs::UiIpcEpoch(1),
                vmux_ecs::UiIpcReady,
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
            include_str!("../../../../vmux_browser/src/feature.ron"),
        ];
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), ProjectionPlugin))
            .insert_resource(AppSettings::default());
        let page = app.world_mut().spawn(Settings).id();
        for source in manifests {
            let feature = vmux_feature::manifest::FeatureManifest::parse(source);
            let settings = vmux_feature::manifest::FeatureManifestOps(&feature)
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
        let language = SettingsSchemaView(schema)
            .field("appearance.locale")
            .expect("language field");
        assert_eq!(language.widget, Some(WidgetKind::Select));
        assert_eq!(language.options.first().unwrap().value, "system");
        assert_eq!(
            SettingsSchemaView(schema)
                .field("agent.acp[0].command")
                .unwrap()
                .label
                .as_deref(),
            Some("Command")
        );
        assert_eq!(
            SettingsSchemaView(schema)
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
        let sections = projector.project_sections();

        assert!(sections[0].search_text.contains("agent behavior"));
        assert!(sections[0].search_text.contains("command"));
        assert!(sections[0].search_text.contains("codex"));
    }
}
