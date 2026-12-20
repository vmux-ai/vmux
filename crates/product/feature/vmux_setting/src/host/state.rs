use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::BTreeMap;
use vmux_command::{CommandDispatch, CommandRuntimePlugin};
use vmux_ecs::{UiEvent, UiIpcEventPlugin, UiState};
#[cfg(test)]
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::{
    hosted_page::HostedUiPlugin,
    stack::{OpenPolicy, OpenRequest},
};

use crate::event::{
    CheckForUpdatesEvent, CheckForUpdatesRequest, SettingsEditRequest, SettingsFilterRequest,
    SettingsRequest, SettingsResetRequest,
};
use crate::state::SettingsUiState;
use crate::{
    AppearanceSettings, SettingsDefaults, SettingsDocument, SettingsPatch, SettingsRegistry,
    SettingsSaveRequest, SettingsSyncSet,
};
use vmux_ui::i18n::{Locale, TranslationValue};

use super::projection::SettingsRenderProjection;
use crate::schema::SettingsSchema;

pub(super) struct StatePlugin;

impl Plugin for StatePlugin {
    fn build(&self, app: &mut App) {
        #[cfg(test)]
        app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.init_resource::<LocalEditApplied>()
            .add_message::<OpenRequest>()
            .add_observer(issue_open_settings)
            .add_message::<CheckForUpdatesRequest>()
            .add_plugins((
                HostedUiPlugin::<Settings>::new(super::SettingsPlugin::manifest()),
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
    }
}

#[derive(Resource, Default)]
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

#[vmux_command::command]
struct OpenSettingsBinding;

fn issue_open_settings(
    trigger: On<CommandDispatch>,
    registered: Query<(), With<OpenSettingsBinding>>,
    mut requests: MessageWriter<OpenRequest>,
) {
    if registered.contains(trigger.event().command) {
        requests.write(OpenRequest {
            url: Some(crate::SettingsPlugin::url().to_string()),
            policy: OpenPolicy::FocusReusable,
        });
    }
}

fn settings_request(
    trigger: On<UiEvent<SettingsRequest>>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
    registry: Res<SettingsRegistry>,
    mut document: ResMut<SettingsDocument>,
    mut local_edit: ResMut<LocalEditApplied>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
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
    match patch.apply(&registry, &mut document) {
        Ok(()) => {
            local_edit.0 = true;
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

struct NumericBounds {
    min: Option<f64>,
    max: Option<f64>,
}

impl NumericBounds {
    fn check(&self, value: f64, locale: &Locale) -> Result<(), String> {
        if let Some(min) = self.min
            && value < min
        {
            let text = min.to_string();
            return Err(locale.translate_with(
                "settings-error-below-min",
                &[("min", TranslationValue::String(&text))],
            ));
        }
        if let Some(max) = self.max
            && value > max
        {
            let text = max.to_string();
            return Err(locale.translate_with(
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
    registry: Res<SettingsRegistry>,
    mut document: ResMut<SettingsDocument>,
    appearance: Option<Res<AppearanceSettings>>,
    mut local_edit: ResMut<LocalEditApplied>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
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
        .as_deref()
        .map(|a| a.locale.as_str())
        .unwrap_or("system");
    let locale = Locale::requested(Some(locale_str));
    let bounds = NumericBounds {
        min: field.min,
        max: field.max,
    };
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
                if let Err(err) = bounds.check(parsed as f64, &locale) {
                    view.errors.insert(path.clone(), err);
                    return;
                }
                serde_json::json!(parsed)
            }
        }
        crate::state::SettingsRenderFieldKind::Number { .. } => {
            let Ok(parsed) = draft.trim().parse::<f64>() else {
                view.errors.insert(
                    path.clone(),
                    locale.translate("settings-error-invalid-number"),
                );
                return;
            };
            if !parsed.is_finite() {
                view.errors.insert(
                    path.clone(),
                    locale.translate("settings-error-invalid-number"),
                );
                return;
            }
            if let Err(err) = bounds.check(parsed, &locale) {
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
    match patch.apply(&registry, &mut document) {
        Ok(()) => {
            local_edit.0 = true;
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
    document: Res<SettingsDocument>,
    mut local_edit: ResMut<LocalEditApplied>,
    mut views: Query<&mut SettingsViewState, With<Settings>>,
) {
    if !document.is_changed() {
        return;
    }
    if local_edit.0 {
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
    registry: Res<SettingsRegistry>,
    mut document: ResMut<SettingsDocument>,
    mut local_edit: ResMut<LocalEditApplied>,
    defaults: Option<Res<SettingsDefaults>>,
    mut saves: MessageWriter<SettingsSaveRequest>,
) {
    let event = trigger.event();
    let path = &event.payload.path;
    let mut fallback = serde_json::Map::new();
    for entry in &registry.entries {
        let _ = (entry.write_default)(&mut fallback);
    }
    let baseline = match defaults.as_deref() {
        Some(d) if !d.values.is_empty() => &d.values,
        _ => &fallback,
    };
    let root = serde_json::Value::Object(baseline.clone());
    let default_value = super::projection::DefaultLookup(&root).get(path).cloned();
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
    match patch.apply(&registry, &mut document) {
        Ok(()) => {
            local_edit.0 = true;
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
    use vmux_ecs::{
        Active, PageMetadata, PageNavigation, PageOpenHandled, PageOpenId, PageOpenRequest,
        PageOpenTarget, PageOpenTask, StackCommandSet,
    };
    use vmux_layout::hosted_page::{HostedPagePlugin, HostedUiPlugin};
    use vmux_layout::pane::Pane;
    use vmux_layout::space::{CurrentSpace, Space};
    use vmux_layout::stack::{Stack, StackPlugin};
    use vmux_layout::tab::{CloseTabRequest, Tab};

    struct CommandFixture {
        app: App,
        existing: Option<Entity>,
    }

    impl CommandFixture {
        fn new(existing_url: Option<&str>) -> Self {
            let mut app = App::new();
            app.add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                StatePlugin,
                StackPlugin,
            ))
            .add_message::<vmux_ecs::LauncherDismissRequest>()
            .add_message::<CloseTabRequest>()
            .add_message::<SettingsSaveRequest>()
            .init_resource::<SettingsRegistry>()
            .init_resource::<SettingsDocument>()
            .init_resource::<AppearanceSettings>()
            .init_resource::<vmux_layout::settings::LayoutSettings>()
            .configure_sets(
                Update,
                StackCommandSet.in_set(vmux_command::ReadCommandRequests),
            );
            let space = app.world_mut().spawn((Space, CurrentSpace, Active)).id();
            let tab = app
                .world_mut()
                .spawn((Tab::default(), vmux_ecs::LastActivatedAt(2), ChildOf(space)))
                .id();
            let pane = app
                .world_mut()
                .spawn((Pane, vmux_ecs::LastActivatedAt(2), ChildOf(tab)))
                .id();
            app.world_mut().spawn((
                Stack::default(),
                vmux_ecs::LastActivatedAt(2),
                PageMetadata {
                    url: "https://example.com/".to_string(),
                    ..Default::default()
                },
                ChildOf(pane),
            ));
            let mut existing = None;
            if let Some(url) = existing_url {
                existing = Some(
                    app.world_mut()
                        .spawn((
                            Stack::default(),
                            vmux_ecs::LastActivatedAt(1),
                            PageMetadata {
                                url: url.to_string(),
                                ..Default::default()
                            },
                            ChildOf(pane),
                        ))
                        .id(),
                );
            }
            app.update();
            Self { app, existing }
        }

        fn open(&mut self, count: usize) -> Vec<PageOpenRequest> {
            let caller = self.app.world_mut().spawn_empty().id();
            for _ in 0..count {
                self.app
                    .world_mut()
                    .write_message(vmux_command::CommandInvocation::new(
                        caller,
                        "open_settings",
                    ));
            }
            self.app.update();
            self.app
                .world_mut()
                .resource_mut::<Messages<PageOpenRequest>>()
                .drain()
                .collect()
        }

        fn settings(&mut self) -> Vec<(Entity, String)> {
            let mut pages = Vec::new();
            let mut query = self
                .app
                .world_mut()
                .query_filtered::<(Entity, &PageMetadata), With<Stack>>();
            for (entity, metadata) in query.iter(self.app.world()) {
                if metadata.url.split('#').next() == Some(crate::SettingsPlugin::url()) {
                    pages.push((entity, metadata.url.clone()));
                }
            }
            pages
        }
    }

    #[test]
    fn repeated_settings_commands_reuse_the_page_and_preserve_its_section() {
        for existing_url in [
            None,
            Some("vmux://settings/"),
            Some("vmux://settings/#appearance"),
        ] {
            let mut fixture = CommandFixture::new(existing_url);
            let opens = fixture.open(3);
            let pages = fixture.settings();
            assert_eq!(pages.len(), 1);
            let (settings, url) = &pages[0];
            if let Some(existing) = fixture.existing {
                assert!(opens.is_empty());
                assert_eq!(*settings, existing);
                assert_eq!(url, existing_url.unwrap());
            } else {
                assert!(!opens.is_empty());
                for request in opens {
                    assert!(
                        matches!(request.target, PageOpenTarget::Stack(target) if target == *settings)
                    );
                }
            }
            assert!(
                fixture
                    .app
                    .world()
                    .get::<vmux_ecs::LastActivatedAt>(*settings)
                    .unwrap()
                    .0
                    > 2
            );
            assert!(fixture.open(1).is_empty());
            assert_eq!(fixture.settings(), pages);
        }
    }

    #[test]
    fn settings_page_open_spawns_marker_and_handles() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(HostedPagePlugin)
            .add_plugins(HostedUiPlugin::<Settings>::new(
                super::super::SettingsPlugin::manifest(),
            ));
        let navigation = PageOpenId::new();
        let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
        let claimed = app
            .world_mut()
            .spawn(PageOpenTask {
                id: navigation,
                stack,
                url: crate::SettingsPlugin::url().to_string(),
                request_id: None,
            })
            .id();
        let decoy = app
            .world_mut()
            .spawn(PageOpenTask {
                id: PageOpenId::new(),
                stack,
                url: "vmux://history/".to_string(),
                request_id: None,
            })
            .id();
        app.update();
        assert!(app.world().get::<PageOpenHandled>(claimed).is_some());
        assert!(app.world().get::<PageOpenHandled>(decoy).is_none());
        let mut q = app.world_mut().query_filtered::<(), With<Settings>>();
        assert_eq!(q.iter(app.world()).count(), 1);
    }

    #[test]
    fn settings_page_open_dedupes_per_stack() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(HostedPagePlugin)
            .add_plugins(HostedUiPlugin::<Settings>::new(
                super::super::SettingsPlugin::manifest(),
            ));
        let navigation = PageOpenId::new();
        let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
        for _ in 0..2 {
            app.world_mut().spawn(PageOpenTask {
                id: navigation,
                stack,
                url: crate::SettingsPlugin::url().to_string(),
                request_id: None,
            });
        }
        app.update();
        let mut q = app.world_mut().query_filtered::<(), With<Settings>>();
        assert_eq!(q.iter(app.world()).count(), 1);
    }

    #[test]
    fn invalid_edit_captures_validation_error_and_reset_restores_default() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            crate::SettingsRuntimePlugin,
            crate::SettingsSectionPlugin::<vmux_layout::settings::LayoutSettings>::default(),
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
            app.world()
                .resource::<vmux_layout::settings::LayoutSettings>()
                .pane
                .gap,
            18.0
        );

        app.world_mut()
            .resource_mut::<vmux_layout::settings::LayoutSettings>()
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
            app.world()
                .resource::<vmux_layout::settings::LayoutSettings>()
                .pane
                .gap,
            vmux_layout::settings::LayoutSettings::default().pane.gap
        );
    }
}
