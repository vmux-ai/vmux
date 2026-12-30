use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use vmux_contract::page_open::{OpenPolicy, OpenRequest};
use vmux_ecs::page::HostedUiPlugin;
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiState};
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};
#[cfg(test)]
use vmux_manifest::manifest::ManifestPlugin;

use crate::event::{
    CheckForUpdatesEvent, CheckForUpdatesRequest, SettingsEditRequest, SettingsFilterRequest,
    SettingsRequest, SettingsResetRequest,
};
use crate::state::{SettingsFlagsUiState, SettingsUiState};
use crate::{
    AppearanceSettings, SettingsDefaults, SettingsDocument, SettingsPatch, SettingsRegistry,
    SettingsSaveRequest, SettingsSyncSet,
};
use vmux_ui::i18n::{Locale, TranslationValue};

use super::flags::{SettingsFlagsProjection, SettingsFlagsViewState};
use super::projection::SettingsRenderProjection;
use crate::schema::SettingsSchema;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(ManifestPlugin::new(crate::Feature::MANIFEST));
        app.add_message::<OpenRequest>()
            .add_observer(issue_open_settings)
            .add_message::<CheckForUpdatesRequest>()
            .add_plugins((
                CommandBindingPlugin {
                    registrations: &[OpenSettingsBinding::COMMAND_BINDING],
                },
                HostedUiPlugin::<Settings>::new(super::SettingPlugin::manifest()),
                UiIpcEventPlugin::<(
                    SettingsRequest,
                    SettingsEditRequest,
                    SettingsFilterRequest,
                    SettingsResetRequest,
                    CheckForUpdatesEvent,
                )>::default(),
            ))
            .add_observer(settings_request)
            .add_observer(edit)
            .add_observer(filter)
            .add_observer(reset)
            .add_observer(check_for_updates)
            .add_systems(Update, clear_external_drafts.after(SettingsSyncSet::Pull));
        let world = app.world_mut();
        if world
            .query::<&LocalEditApplied>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Settings local edit applied"),
                LocalEditApplied::default(),
            ));
        }
    }
}

#[derive(Component, Default)]
struct LocalEditApplied(bool);

#[derive(Component, Default)]
#[require(
    UiState<SettingsUiState>,
    UiState<SettingsFlagsUiState>,
    SettingsSchema,
    SettingsRenderProjection,
    SettingsViewState,
    SettingsFlagsProjection,
    SettingsFlagsViewState
)]
pub struct Settings;

#[derive(Component, Default)]
pub(super) struct SettingsViewState {
    pub(super) query: String,
    pub(super) drafts: BTreeMap<String, String>,
    pub(super) errors: BTreeMap<String, String>,
}

#[vmux_manifest::command::command]
struct OpenSettingsBinding;

fn issue_open_settings(
    trigger: On<CommandDispatch>,
    registered: Query<(), With<OpenSettingsBinding>>,
    mut requests: MessageWriter<OpenRequest>,
) {
    if registered.contains(trigger.event().command) {
        requests.write(OpenRequest {
            url: Some(crate::SettingPlugin::url().to_string()),
            policy: OpenPolicy::FocusReusable,
        });
    }
}

fn settings_request(
    trigger: On<UiEvent<SettingsRequest>>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
    registries: Query<&SettingsRegistry>,
    mut documents: Query<&mut SettingsDocument>,
    mut local_edits: Query<&mut LocalEditApplied>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let (Some(registry), Some(mut document)) =
        (registries.iter().next(), documents.iter_mut().next())
    else {
        return;
    };
    let event = trigger.event();
    let evt = &event.payload;
    let value = match serde_json::Value::try_from(&evt.value) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("settings: invalid value for path {}: {e}", evt.path);
            if let Ok(mut view) = views.get_mut(event.page) {
                view.errors.insert(evt.path.clone(), e.to_string());
            }
            return;
        }
    };
    let patch = SettingsPatch {
        path: evt.path.clone(),
        value,
        from_agent: false,
    };
    match patch.apply(registry, &mut document) {
        Ok(()) => {
            if let Ok(mut local_edit) = local_edits.single_mut() {
                local_edit.0 = true;
            }
            for mut view in &mut views {
                view.drafts.remove(&evt.path);
                view.errors.remove(&evt.path);
            }
            saves.write(SettingsSaveRequest);
        }
        Err(e) => {
            tracing::warn!("settings: update {} rejected: {}", evt.path, e);
            if let Ok(mut view) = views.get_mut(event.page) {
                view.errors.insert(evt.path.clone(), e);
            }
        }
    }
}

struct NumericBounds<'a> {
    min: Option<f64>,
    max: Option<f64>,
    value: f64,
    locale: &'a Locale,
}

impl From<NumericBounds<'_>> for Result<(), String> {
    fn from(bounds: NumericBounds<'_>) -> Self {
        if let Some(min) = bounds.min
            && bounds.value < min
        {
            let text = min.to_string();
            return Err(bounds.locale.translate_with(
                "settings-error-below-min",
                &[("min", TranslationValue::String(&text))],
            ));
        }
        if let Some(max) = bounds.max
            && bounds.value > max
        {
            let text = max.to_string();
            return Err(bounds.locale.translate_with(
                "settings-error-above-max",
                &[("max", TranslationValue::String(&text))],
            ));
        }
        Ok(())
    }
}

fn edit(
    trigger: On<UiEvent<SettingsEditRequest>>,
    mut views: Query<(Entity, &mut SettingsViewState, &SettingsRenderProjection), With<Settings>>,
    registries: Query<&SettingsRegistry>,
    mut documents: Query<&mut SettingsDocument>,
    appearance: Query<&AppearanceSettings>,
    mut local_edits: Query<&mut LocalEditApplied>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let (Some(registry), Some(mut document)) =
        (registries.iter().next(), documents.iter_mut().next())
    else {
        return;
    };
    let event = trigger.event();
    let Ok((_, mut view, projection)) = views.get_mut(event.page) else {
        return;
    };
    let path = &event.payload.path;
    let draft = &event.payload.draft;
    view.drafts.insert(path.clone(), draft.clone());
    let Some(field) = projection.0.fields.iter().find(|field| field.path == *path) else {
        return;
    };
    let locale_str = appearance
        .iter()
        .next()
        .map(|a| a.locale.as_str())
        .unwrap_or("system");
    let locale = Locale::requested(Some(locale_str));
    let value = match &field.kind {
        crate::state::SettingsRenderFieldKind::Integer { .. } => {
            if draft.trim().is_empty() {
                serde_json::Value::Null
            } else {
                let Ok(parsed) = draft.trim().parse::<u64>() else {
                    view.errors.insert(
                        path.clone(),
                        locale.translate("settings-error-invalid-integer"),
                    );
                    return;
                };
                if let Err(err) = Result::from(NumericBounds {
                    min: field.min,
                    max: field.max,
                    value: parsed as f64,
                    locale: &locale,
                }) {
                    view.errors.insert(path.clone(), err);
                    return;
                }
                serde_json::json!(parsed)
            }
        }
        crate::state::SettingsRenderFieldKind::Number { .. } => {
            let Some(parsed) = draft
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite())
            else {
                view.errors.insert(
                    path.clone(),
                    locale.translate("settings-error-invalid-number"),
                );
                return;
            };
            if let Err(err) = Result::from(NumericBounds {
                min: field.min,
                max: field.max,
                value: parsed,
                locale: &locale,
            }) {
                view.errors.insert(path.clone(), err);
                return;
            }
            serde_json::json!(parsed)
        }
        crate::state::SettingsRenderFieldKind::Text { .. } => serde_json::json!(draft),
        _ => return,
    };
    let patch = SettingsPatch {
        path: path.clone(),
        value,
        from_agent: false,
    };
    match patch.apply(registry, &mut document) {
        Ok(()) => {
            if let Ok(mut local_edit) = local_edits.single_mut() {
                local_edit.0 = true;
            }
            for (entity, mut view, _) in &mut views {
                view.errors.remove(path);
                if entity != event.page {
                    view.drafts.remove(path);
                }
            }
            saves.write(SettingsSaveRequest);
        }
        Err(error) => {
            tracing::warn!("settings: update {path} rejected: {error}");
            if let Ok((_, mut view, _)) = views.get_mut(event.page) {
                view.errors.insert(path.clone(), error);
            }
        }
    }
}

fn clear_external_drafts(
    changed_documents: Query<(), Changed<SettingsDocument>>,
    mut local_edits: Query<&mut LocalEditApplied>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
) {
    if changed_documents.is_empty() {
        return;
    }
    if let Ok(mut local_edit) = local_edits.single_mut()
        && local_edit.0
    {
        local_edit.0 = false;
        return;
    }
    for mut view in &mut views {
        view.drafts.clear();
        view.errors.clear();
    }
}

fn reset(
    trigger: On<UiEvent<SettingsResetRequest>>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
    registries: Query<&SettingsRegistry>,
    mut documents: Query<&mut SettingsDocument>,
    mut local_edits: Query<&mut LocalEditApplied>,
    defaults: Query<&SettingsDefaults>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let (Some(registry), Some(mut document)) =
        (registries.iter().next(), documents.iter_mut().next())
    else {
        return;
    };
    let event = trigger.event();
    let path = &event.payload.path;
    let mut fallback = serde_json::Map::new();
    for entry in &registry.entries {
        let _ = (entry.write_default)(&mut fallback);
    }
    let baseline = match defaults.iter().next() {
        Some(d) if !d.values.is_empty() => &d.values,
        _ => &fallback,
    };
    let root = serde_json::Value::Object(baseline.clone());
    let default_value =
        Option::<&serde_json::Value>::from(super::projection::DefaultLookup(&root, path)).cloned();
    let Some(default_value) = default_value else {
        let error = format!("unknown default setting path: {path}");
        tracing::warn!("settings: reset {path} rejected: {error}");
        if let Ok(mut view) = views.get_mut(event.page) {
            view.errors.insert(path.clone(), error);
        }
        return;
    };
    let patch = SettingsPatch {
        path: path.clone(),
        value: default_value,
        from_agent: false,
    };
    match patch.apply(registry, &mut document) {
        Ok(()) => {
            if let Ok(mut local_edit) = local_edits.single_mut() {
                local_edit.0 = true;
            }
            for mut view in &mut views {
                view.drafts.remove(path);
                view.errors.remove(path);
            }
            saves.write(SettingsSaveRequest);
        }
        Err(error) => {
            tracing::warn!("settings: reset {path} rejected: {error}");
            if let Ok(mut view) = views.get_mut(event.page) {
                view.errors.insert(path.clone(), error);
            }
        }
    }
}

fn filter(
    trigger: On<UiEvent<SettingsFilterRequest>>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
) {
    let Ok(mut view) = views.get_mut(trigger.event_target()) else {
        return;
    };
    view.query.clone_from(&trigger.event().payload.query);
}

fn check_for_updates(
    _trigger: On<UiEvent<CheckForUpdatesEvent>>,
    mut requests: MessageWriter<CheckForUpdatesRequest>,
) {
    requests.write(CheckForUpdatesRequest);
}

#[cfg(test)]
mod page_open_tests {
    use super::*;
    use serde::{Deserialize, Serialize};
    use vmux_ecs::PageMetadata;
    use vmux_ecs::page::HostsPage;
    use vmux_manifest::command::{CommandInvocation, CommandRuntimePlugin};
    use vmux_manifest::settings::SettingsSection;

    #[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
    struct TestPaneSettings {
        gap: f32,
    }

    impl Default for TestPaneSettings {
        fn default() -> Self {
            Self { gap: 8.0 }
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, Component)]
    struct TestLayoutSettings {
        #[serde(default)]
        pane: TestPaneSettings,
    }

    impl SettingsSection for TestLayoutSettings {
        const KEY: Option<&'static str> = Some("layout");
    }

    #[test]
    fn open_settings_command_requests_reusable_settings_page() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            CommandRuntimePlugin,
            StatePlugin,
        ))
        .add_message::<SettingsSaveRequest>();
        app.world_mut()
            .spawn((SettingsRegistry::default(), SettingsDocument::default()));
        AppearanceSettings::ensure_in(app.world_mut());

        let caller = app.world_mut().spawn_empty().id();
        for _ in 0..3 {
            app.world_mut()
                .write_message(CommandInvocation::new(caller, "open_settings"));
        }
        app.update();

        let opens: Vec<OpenRequest> = app
            .world_mut()
            .resource_mut::<Messages<OpenRequest>>()
            .drain()
            .collect();
        assert_eq!(opens.len(), 3);
        for request in opens {
            assert_eq!(request.url.as_deref(), Some(crate::SettingPlugin::url()));
            assert_eq!(request.policy, OpenPolicy::FocusReusable);
        }
    }

    #[test]
    fn hosted_ui_marks_and_unmarks_settings_pages_by_url() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            HostedUiPlugin::<Settings>::new(super::super::SettingPlugin::manifest()),
        ));
        let matching = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: crate::SettingPlugin::url().to_string(),
                    ..Default::default()
                },
            ))
            .id();
        let decoy = app
            .world_mut()
            .spawn((
                HostsPage,
                PageMetadata {
                    url: "vmux://history/".to_string(),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        assert!(app.world().get::<Settings>(matching).is_some());
        assert!(app.world().get::<Settings>(decoy).is_none());

        app.world_mut().entity_mut(matching).insert(PageMetadata {
            url: "vmux://history/".to_string(),
            ..Default::default()
        });
        app.update();
        assert!(app.world().get::<Settings>(matching).is_none());
    }

    #[test]
    fn invalid_edit_captures_validation_error_and_reset_restores_default() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            crate::SettingsRuntimePlugin,
            crate::SettingsSectionPlugin::<TestLayoutSettings>::default(),
            StatePlugin,
            super::super::projection::ProjectionPlugin,
        ));
        let page = app.world_mut().spawn(Settings).id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page,
            payload: SettingsEditRequest {
                path: "layout.pane.gap".to_string(),
                draft: "not-a-number".to_string(),
            },
        });
        app.update();
        let view = app.world().get::<SettingsViewState>(page).unwrap();
        assert!(view.errors.contains_key("layout.pane.gap"));

        let other = app.world_mut().spawn(Settings).id();
        app.update();

        app.world_mut().trigger(UiEvent {
            page: other,
            payload: SettingsEditRequest {
                path: "layout.pane.gap".to_string(),
                draft: "10".to_string(),
            },
        });
        app.update();
        app.world_mut().trigger(UiEvent {
            page,
            payload: SettingsEditRequest {
                path: "layout.pane.gap".to_string(),
                draft: "18".to_string(),
            },
        });
        app.update();
        let view = app.world().get::<SettingsViewState>(page).unwrap();
        assert_eq!(
            view.drafts.get("layout.pane.gap").map(String::as_str),
            Some("18")
        );
        assert!(!view.errors.contains_key("layout.pane.gap"));
        assert!(
            !app.world()
                .get::<SettingsViewState>(other)
                .unwrap()
                .drafts
                .contains_key("layout.pane.gap")
        );
        assert_eq!(
            TestLayoutSettings::get_in(app.world_mut())
                .unwrap()
                .pane
                .gap,
            18.0
        );

        TestLayoutSettings::get_mut_in(app.world_mut())
            .unwrap()
            .pane
            .gap = 24.0;
        app.update();
        assert!(
            !app.world()
                .get::<SettingsViewState>(page)
                .unwrap()
                .drafts
                .contains_key("layout.pane.gap")
        );

        app.world_mut().trigger(UiEvent {
            page,
            payload: SettingsResetRequest {
                path: "layout.pane.gap".to_string(),
            },
        });
        app.update();
        let view = app.world().get::<SettingsViewState>(page).unwrap();
        assert!(!view.drafts.contains_key("layout.pane.gap"));
        assert!(!view.errors.contains_key("layout.pane.gap"));
        assert_eq!(
            TestLayoutSettings::get_in(app.world_mut())
                .unwrap()
                .pane
                .gap,
            TestLayoutSettings::default().pane.gap
        );
    }
}
