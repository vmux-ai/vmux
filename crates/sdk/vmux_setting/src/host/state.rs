use std::collections::BTreeMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::UiState;
use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};

use super::projection::SettingsRenderProjection;
use crate::event::{
    ApplyValueRequest, CheckForUpdatesRequest, EditDraftRequest, FilterQueryRequest,
    ResetValueRequest,
};
use crate::schema::SettingsSchema;
use crate::state::SettingsUiState;
use crate::{
    AppearanceSettings, SettingsDefaults, SettingsDocument, SettingsPatch, SettingsPatchApplied,
    SettingsRegistry, SettingsSaveRequest, SettingsSyncSet,
};

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CheckForUpdatesRequest>()
            .add_observer(apply_value)
            .add_observer(edit)
            .add_observer(filter)
            .add_observer(reset)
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
    SettingsSchema,
    SettingsRenderProjection,
    SettingsViewState
)]
pub struct Settings;

#[derive(Component, Default)]
pub(super) struct SettingsViewState {
    pub(super) query: String,
    pub(super) drafts: BTreeMap<String, String>,
    pub(super) errors: BTreeMap<String, String>,
}

fn apply_value(
    trigger: On<ApplyValueRequest>,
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
    let page = trigger.event_target();
    let value = match serde_json::Value::try_from(&event.value) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!("settings: invalid value for path {}: {e}", event.path);
            if let Ok(mut view) = views.get_mut(page) {
                view.errors.insert(event.path.clone(), e.to_string());
            }
            return;
        }
    };
    let patch = SettingsPatch {
        path: event.path.clone(),
        value,
        from_agent: false,
    };
    match SettingsPatchApplied::try_from((registry, &mut *document, patch)) {
        Ok(SettingsPatchApplied) => {
            if let Ok(mut local_edit) = local_edits.single_mut() {
                local_edit.0 = true;
            }
            for mut view in &mut views {
                view.drafts.remove(&event.path);
                view.errors.remove(&event.path);
            }
            saves.write(SettingsSaveRequest);
        }
        Err(e) => {
            tracing::warn!("settings: update {} rejected: {}", event.path, e);
            if let Ok(mut view) = views.get_mut(page) {
                view.errors.insert(event.path.clone(), e);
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
            return Err(String::from(FormattedText(
                bounds.locale,
                "settings-error-below-min",
                &[("min", TranslationValue::String(&text))],
            )));
        }
        if let Some(max) = bounds.max
            && bounds.value > max
        {
            let text = max.to_string();
            return Err(String::from(FormattedText(
                bounds.locale,
                "settings-error-above-max",
                &[("max", TranslationValue::String(&text))],
            )));
        }
        Ok(())
    }
}

fn edit(
    trigger: On<EditDraftRequest>,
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
    let page = trigger.event_target();
    let Ok((_, mut view, projection)) = views.get_mut(page) else {
        return;
    };
    let path = &event.path;
    let draft = &event.draft;
    view.drafts.insert(path.clone(), draft.clone());
    let Some(field) = projection.0.fields.iter().find(|field| field.path == *path) else {
        return;
    };
    let locale_str = appearance
        .iter()
        .next()
        .map(|a| a.locale.as_ref())
        .unwrap_or("system");
    let locale = Locale::from(Some(locale_str));
    let value = match &field.kind {
        crate::state::SettingsRenderFieldKind::Integer { .. } => {
            if draft.trim().is_empty() {
                serde_json::Value::Null
            } else {
                let Ok(parsed) = draft.trim().parse::<u64>() else {
                    view.errors.insert(
                        path.clone(),
                        String::from(LocalizedText(&locale, "settings-error-invalid-integer")),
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
                    String::from(LocalizedText(&locale, "settings-error-invalid-number")),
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
    match SettingsPatchApplied::try_from((registry, &mut *document, patch)) {
        Ok(SettingsPatchApplied) => {
            if let Ok(mut local_edit) = local_edits.single_mut() {
                local_edit.0 = true;
            }
            for (entity, mut view, _) in &mut views {
                view.errors.remove(path);
                if entity != page {
                    view.drafts.remove(path);
                }
            }
            saves.write(SettingsSaveRequest);
        }
        Err(error) => {
            tracing::warn!("settings: update {path} rejected: {error}");
            if let Ok((_, mut view, _)) = views.get_mut(page) {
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
    trigger: On<ResetValueRequest>,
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
    let page = trigger.event_target();
    let path = &trigger.event().path;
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
        if let Ok(mut view) = views.get_mut(page) {
            view.errors.insert(path.clone(), error);
        }
        return;
    };
    let patch = SettingsPatch {
        path: path.clone(),
        value: default_value,
        from_agent: false,
    };
    match SettingsPatchApplied::try_from((registry, &mut *document, patch)) {
        Ok(SettingsPatchApplied) => {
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
            if let Ok(mut view) = views.get_mut(page) {
                view.errors.insert(path.clone(), error);
            }
        }
    }
}

fn filter(
    trigger: On<FilterQueryRequest>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
) {
    let Ok(mut view) = views.get_mut(trigger.event_target()) else {
        return;
    };
    view.query.clone_from(&trigger.event().query);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};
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
    fn invalid_edit_captures_validation_error_and_reset_restores_default() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            crate::runtime::SettingsRuntimePlugin,
            crate::SettingsSectionPlugin::<TestLayoutSettings>::default(),
            StatePlugin,
            super::super::projection::ProjectionPlugin,
        ));
        let page = app.world_mut().spawn(Settings).id();
        app.update();

        app.world_mut().trigger(EditDraftRequest {
            entity: page,
            path: "layout.pane.gap".to_string(),
            draft: "not-a-number".to_string(),
        });
        app.update();
        let view = app.world().get::<SettingsViewState>(page).unwrap();
        assert!(view.errors.contains_key("layout.pane.gap"));

        let other = app.world_mut().spawn(Settings).id();
        app.update();

        app.world_mut().trigger(EditDraftRequest {
            entity: other,
            path: "layout.pane.gap".to_string(),
            draft: "10".to_string(),
        });
        app.update();
        app.world_mut().trigger(EditDraftRequest {
            entity: page,
            path: "layout.pane.gap".to_string(),
            draft: "18".to_string(),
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

        app.world_mut().trigger(ResetValueRequest {
            entity: page,
            path: "layout.pane.gap".to_string(),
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
