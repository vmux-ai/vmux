use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Changed, Commands, Entity, If, IntoScheduleConfigs, MessageWriter, Name, On, Populated,
    PopulatedMessageReader, Single, With,
};
use vmux_api::json::JsonValue;
use vmux_ecs::{DomainSet, PageOpenRequest, PageOpenTarget, UiEvent, UiIpcEventPlugin};
use vmux_manifest::settings::{
    AppearanceSettings, ApplyValueRequest, CheckForUpdatesRequest, EditDraftRequest,
    FilterQueryRequest, ResetValueRequest, SettingsLoadSet, SettingsStore, SettingsSyncSet,
};

use crate::AppearanceState;
use crate::LayoutStartupSet;
use crate::page::SettingsPageSpawnRequest;
use crate::page_open::OpenRequest;

pub const SETTINGS_PAGE_URL: &str = "vmux://settings/";

#[vmux_api::ui_event]
pub struct CheckForUpdatesEvent;

#[vmux_api::ui_event(Default, Eq, version = 2)]
pub struct SettingsRequest {
    pub path: String,
    pub value: JsonValue,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsEditRequest {
    pub path: String,
    pub draft: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsFilterRequest {
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsResetRequest {
    pub path: String,
}

pub struct SettingsPageBridgePlugin;

impl Plugin for SettingsPageBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(
            SettingsRequest,
            SettingsEditRequest,
            SettingsFilterRequest,
            SettingsResetRequest,
            CheckForUpdatesEvent,
        )>::default())
            .add_message::<SettingsPageSpawnRequest>()
            .add_message::<OpenRequest>()
            .add_message::<PageOpenRequest>()
            .add_message::<CheckForUpdatesRequest>()
            .configure_sets(Startup, SettingsLoadSet.before(LayoutStartupSet::Window))
            .add_observer(on_settings_request)
            .add_observer(on_settings_edit)
            .add_observer(on_settings_filter)
            .add_observer(on_settings_reset)
            .add_observer(on_check_for_updates)
            .add_systems(Startup, sync_appearance_state.after(SettingsLoadSet))
            .add_systems(Update, sync_appearance_state.after(SettingsSyncSet::Push))
            .add_systems(Update, respond_settings_spawn.in_set(DomainSet::Domain));
        let world = app.world_mut();
        if world
            .query::<&AppearanceState>()
            .iter(world)
            .next()
            .is_none()
        {
            let store = world
                .query_filtered::<Entity, With<SettingsStore>>()
                .iter(world)
                .next()
                .unwrap_or_else(|| world.spawn((Name::new("Settings"), SettingsStore)).id());
            world.entity_mut(store).insert(AppearanceState::default());
        }
    }
}

fn on_settings_request(trigger: On<UiEvent<SettingsRequest>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(ApplyValueRequest {
        entity: event.page,
        path: event.payload.path.clone(),
        value: event.payload.value.clone(),
    });
}

fn on_settings_edit(trigger: On<UiEvent<SettingsEditRequest>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(EditDraftRequest {
        entity: event.page,
        path: event.payload.path.clone(),
        draft: event.payload.draft.clone(),
    });
}

fn on_settings_filter(trigger: On<UiEvent<SettingsFilterRequest>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(FilterQueryRequest {
        entity: event.page,
        query: event.payload.query.clone(),
    });
}

fn on_settings_reset(trigger: On<UiEvent<SettingsResetRequest>>, mut commands: Commands) {
    let event = trigger.event();
    commands.trigger(ResetValueRequest {
        entity: event.page,
        path: event.payload.path.clone(),
    });
}

fn on_check_for_updates(
    _trigger: On<UiEvent<CheckForUpdatesEvent>>,
    mut requests: MessageWriter<CheckForUpdatesRequest>,
) {
    requests.write(CheckForUpdatesRequest);
}

fn respond_settings_spawn(
    mut reader: PopulatedMessageReader<SettingsPageSpawnRequest>,
    mut page_open: MessageWriter<PageOpenRequest>,
) {
    for req in reader.read() {
        page_open.write(PageOpenRequest {
            target: PageOpenTarget::Stack(req.target_stack),
            url: SETTINGS_PAGE_URL.to_string(),
            request_id: None,
        });
    }
}

fn sync_appearance_state(
    If(appearance): If<Single<&AppearanceSettings, Changed<AppearanceSettings>>>,
    mut states: Populated<&mut AppearanceState>,
) {
    let Some(mut state) = states.iter_mut().next() else {
        return;
    };
    let next = AppearanceState {
        mode: appearance.mode,
        preset: appearance.preset.as_ref().to_string(),
        project_icon: appearance.project_icon,
        locale: appearance.locale.clone(),
    };
    if *state != next {
        *state = next;
    }
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;
    use vmux_api::avatar::IdenticonVariant;
    use vmux_api::theme::ThemePreset;
    use vmux_ecs::ColorScheme;
    use vmux_manifest::settings::{SettingsSection, SettingsSectionPlugin};

    use super::*;

    #[test]
    fn settings_request_rkyv_roundtrip() {
        let original = SettingsRequest {
            path: "layout.pane.gap".to_string(),
            value: serde_json::json!(12.0).into(),
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("ser");
        let decoded = rkyv::from_bytes::<SettingsRequest, rancor::Error>(&bytes).expect("de");
        assert_eq!(decoded, original);
    }

    #[test]
    fn check_for_updates_event_rkyv_roundtrip() {
        let original = CheckForUpdatesEvent;
        let bytes = rkyv::to_bytes::<rancor::Error>(&original).expect("ser");
        let decoded = rkyv::from_bytes::<CheckForUpdatesEvent, rancor::Error>(&bytes).expect("de");
        assert_eq!(decoded, original);
    }

    #[test]
    fn appearance_settings_sync_into_ecs_appearance_state() {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            SettingsSectionPlugin::<AppearanceSettings>::default(),
            SettingsPageBridgePlugin,
        ));
        app.update();
        {
            let mut appearance = AppearanceSettings::get_mut_in(app.world_mut()).unwrap();
            appearance.mode = ColorScheme::Light;
            appearance.preset = ThemePreset::Ocean;
            appearance.project_icon = IdenticonVariant::Pixel;
            appearance.locale = "en-US".to_string();
        }
        app.update();
        let state = app
            .world_mut()
            .query::<&AppearanceState>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(state.mode, ColorScheme::Light);
        assert_eq!(state.preset, "ocean");
        assert_eq!(state.project_icon, IdenticonVariant::Pixel);
        assert_eq!(state.locale, "en-US");
    }
}
