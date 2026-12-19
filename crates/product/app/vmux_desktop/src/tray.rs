use bevy::prelude::*;

use crate::runtime::{HideAllWindowsRequest, QuitRequest, ShowAllWindowsRequest};
#[cfg(feature = "recording")]
use vmux_capture::recording::{
    CaptureRecordingFinishRequest, CaptureRecordingPauseRequest, CaptureRecordingResumeRequest,
    RecordingStatus,
};
use vmux_command::{
    CommandDefinition, CommandInvocation, CommandRuntimePlugin, ReadCommandRequests,
};
use vmux_ecs::team::User;
use vmux_layout::settings::ResolvedLocale;
use vmux_menu::MenuSet;
use vmux_ui::i18n::Locale;
#[cfg(feature = "recording")]
use vmux_window::tray::TrayIconUpdate;
use vmux_window::tray::{
    TrayConfig, TrayIconData, TrayItem, TrayItemSelected, TrayItemUpdate, TraySet,
};

const ITEM_BUILD_INFO: &str = "tray_build_info";
const ITEM_TOGGLE: &str = "tray_toggle_windows";
const ITEM_QUIT: &str = "tray_quit";
#[cfg(feature = "recording")]
const ITEM_PAUSE: &str = "tray_pause_recording";
#[cfg(feature = "recording")]
const ITEM_RESUME: &str = "tray_resume_recording";
#[cfg(feature = "recording")]
const ITEM_FINISH: &str = "tray_finish_recording";

pub(crate) struct TrayPlugin;

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CommandRuntimePlugin>() {
            app.add_plugins(CommandRuntimePlugin);
        }
        app.add_plugins(vmux_window::tray::TrayPlugin::default())
            .add_message::<ToggleWindowsRequest>()
            .add_systems(
                Startup,
                configure
                    .after(vmux_setting::SettingsLoadSet)
                    .before(TraySet::Setup),
            )
            .add_systems(
                Update,
                forward_selection
                    .in_set(MenuSet::Dispatch)
                    .after(TraySet::Dispatch),
            )
            .add_systems(Update, toggle_windows.in_set(ReadCommandRequests))
            .add_systems(
                Update,
                (
                    sync_menu_state.after(crate::runtime::ShowAllWindowsSet),
                    sync_recording,
                )
                    .before(TraySet::Apply),
            );
        #[cfg(feature = "recording")]
        app.add_message::<PauseRecordingRequest>()
            .add_message::<ResumeRecordingRequest>()
            .add_message::<FinishRecordingRequest>()
            .add_systems(Update, forward_recording.in_set(ReadCommandRequests));
    }
}

#[vmux_command::command(decode, ITEM_TOGGLE)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct ToggleWindowsRequest;

#[cfg(feature = "recording")]
#[vmux_command::command(decode, ITEM_PAUSE)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct PauseRecordingRequest;

#[cfg(feature = "recording")]
#[vmux_command::command(decode, ITEM_RESUME)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct ResumeRecordingRequest;

#[cfg(feature = "recording")]
#[vmux_command::command(decode, ITEM_FINISH)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct FinishRecordingRequest;

#[derive(Component)]
struct DesktopTrayState {
    last_any_visible: Option<bool>,
    last_locale: Locale,
    #[cfg(feature = "recording")]
    last_status: Option<RecordingStatus>,
}

struct DesktopTrayAssets<'a>(#[allow(dead_code)] &'a DesktopTrayState);

impl DesktopTrayAssets<'_> {
    fn command<T>(id: &str, label: &str) -> (CommandDefinition, vmux_command::CommandMessage)
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        CommandDefinition::new(id, label, "Tray")
            .hidden()
            .native_menu(false)
            .message::<T>()
    }

    fn toggle_label(any_visible: bool, locale: &Locale) -> String {
        if any_visible {
            locale.translate("tray-close-window")
        } else {
            locale.translate("tray-open-window")
        }
    }

    fn product_icon() -> TrayIconData {
        TrayIconData::from_png(vmux_profile::Product::tray_icon())
    }

    #[cfg(feature = "recording")]
    fn recording_icon() -> TrayIconData {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        let (cx, cy, r) = (7.5_f32, 7.5_f32, 5.5_f32);
        for y in 0..16 {
            for x in 0..16 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                if dx * dx + dy * dy <= r * r {
                    rgba.extend_from_slice(&[224, 38, 38, 255]);
                } else {
                    rgba.extend_from_slice(&[0, 0, 0, 0]);
                }
            }
        }
        TrayIconData::from_rgba(rgba, 16, 16)
    }
}

fn configure(locale: Res<ResolvedLocale>, mut commands: Commands) {
    let locale = locale.0.clone();
    let non_release = env!("VMUX_BUILD_PROFILE") != "release";
    let branch_or_hash = if env!("VMUX_GIT_BRANCH").is_empty() {
        env!("VMUX_GIT_HASH")
    } else {
        env!("VMUX_GIT_BRANCH")
    };
    let profile_id = vmux_profile::Profile::current().id().to_owned();
    let build_label = if profile_id == "personal" {
        env!("VMUX_BUILD_TITLE").to_string()
    } else {
        format!("{} · {profile_id}", env!("VMUX_BUILD_TITLE"))
    };
    let tooltip = if non_release {
        build_label.clone()
    } else {
        vmux_profile::Product::name().to_string()
    };
    let mut config = TrayConfig::new(tooltip).with_icon(DesktopTrayAssets::product_icon(), true);
    if non_release {
        config = config.with_title(branch_or_hash);
    }
    commands.insert_resource(config);
    if non_release {
        commands.spawn((
            Name::new("Tray item build info"),
            TrayItem::new(ITEM_BUILD_INFO, build_label, false, 0),
        ));
    }
    let mut toggle = TrayItem::new(
        ITEM_TOGGLE,
        DesktopTrayAssets::toggle_label(true, &locale),
        true,
        1,
    );
    if non_release {
        toggle = toggle.with_separator_before();
    }
    commands.spawn((
        Name::new("Tray item toggle"),
        toggle,
        DesktopTrayAssets::command::<ToggleWindowsRequest>(ITEM_TOGGLE, "Toggle Window"),
    ));
    #[cfg(feature = "recording")]
    {
        commands.spawn((
            Name::new("Tray item pause"),
            TrayItem::new(
                ITEM_PAUSE,
                locale.translate("tray-pause-recording"),
                false,
                2,
            )
            .with_separator_before(),
            DesktopTrayAssets::command::<PauseRecordingRequest>(ITEM_PAUSE, "Pause Recording"),
        ));
        commands.spawn((
            Name::new("Tray item resume"),
            TrayItem::new(
                ITEM_RESUME,
                locale.translate("tray-resume-recording"),
                false,
                3,
            ),
            DesktopTrayAssets::command::<ResumeRecordingRequest>(ITEM_RESUME, "Resume Recording"),
        ));
        commands.spawn((
            Name::new("Tray item finish"),
            TrayItem::new(
                ITEM_FINISH,
                locale.translate("tray-finish-recording"),
                false,
                4,
            ),
            DesktopTrayAssets::command::<FinishRecordingRequest>(ITEM_FINISH, "Finish Recording"),
        ));
    }
    commands.spawn((
        Name::new("Tray item quit"),
        TrayItem::new(ITEM_QUIT, locale.translate("tray-quit"), true, 5).with_separator_before(),
        DesktopTrayAssets::command::<QuitRequest>(ITEM_QUIT, "Quit"),
    ));
    commands.spawn((
        Name::new("Desktop tray state"),
        DesktopTrayState {
            last_any_visible: None,
            last_locale: locale,
            #[cfg(feature = "recording")]
            last_status: None,
        },
    ));
}

fn forward_selection(
    mut selections: MessageReader<TrayItemSelected>,
    users: Query<Entity, With<User>>,
    mut invocations: MessageWriter<CommandInvocation>,
) {
    let caller = users.iter().next().unwrap_or(Entity::PLACEHOLDER);
    for selection in selections.read() {
        invocations.write(CommandInvocation::new(caller, selection.id.clone()));
    }
}

fn toggle_windows(
    mut requests: MessageReader<ToggleWindowsRequest>,
    windows: Query<&Window>,
    mut hide_windows: MessageWriter<HideAllWindowsRequest>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
) {
    for _ in requests.read() {
        if windows.iter().any(|window| window.visible) {
            hide_windows.write(HideAllWindowsRequest);
        } else {
            show_windows.write(ShowAllWindowsRequest);
        }
    }
}

#[cfg(feature = "recording")]
fn forward_recording(
    mut pause: MessageReader<PauseRecordingRequest>,
    mut resume: MessageReader<ResumeRecordingRequest>,
    mut finish: MessageReader<FinishRecordingRequest>,
    mut pause_requests: MessageWriter<CaptureRecordingPauseRequest>,
    mut resume_requests: MessageWriter<CaptureRecordingResumeRequest>,
    mut finish_requests: MessageWriter<CaptureRecordingFinishRequest>,
) {
    for _ in pause.read() {
        pause_requests.write(CaptureRecordingPauseRequest);
    }
    for _ in resume.read() {
        resume_requests.write(CaptureRecordingResumeRequest);
    }
    for _ in finish.read() {
        finish_requests.write(CaptureRecordingFinishRequest);
    }
}

fn sync_menu_state(
    mut state: Single<&mut DesktopTrayState>,
    windows: Query<&Window>,
    locale: Res<ResolvedLocale>,
    mut updates: MessageWriter<TrayItemUpdate>,
) {
    let any_visible = windows.iter().any(|window| window.visible);
    if state.last_any_visible == Some(any_visible) && !locale.is_changed() {
        return;
    }
    state.last_any_visible = Some(any_visible);
    state.last_locale.clone_from(&locale.0);
    updates.write(TrayItemUpdate::label(
        ITEM_TOGGLE,
        DesktopTrayAssets::toggle_label(any_visible, &locale.0),
    ));
    updates.write(TrayItemUpdate::label(
        ITEM_QUIT,
        locale.0.translate("tray-quit"),
    ));
    #[cfg(feature = "recording")]
    {
        updates.write(TrayItemUpdate::label(
            ITEM_PAUSE,
            locale.0.translate("tray-pause-recording"),
        ));
        updates.write(TrayItemUpdate::label(
            ITEM_RESUME,
            locale.0.translate("tray-resume-recording"),
        ));
        updates.write(TrayItemUpdate::label(
            ITEM_FINISH,
            locale.0.translate("tray-finish-recording"),
        ));
    }
}

fn sync_recording(
    #[cfg(feature = "recording")] mut state: Single<&mut DesktopTrayState>,
    #[cfg(feature = "recording")] status: Query<&RecordingStatus>,
    #[cfg(feature = "recording")] mut icon_updates: MessageWriter<TrayIconUpdate>,
    #[cfg(feature = "recording")] mut item_updates: MessageWriter<TrayItemUpdate>,
) {
    #[cfg(feature = "recording")]
    {
        let Ok(status) = status.single() else {
            return;
        };
        if state.last_status == Some(*status) {
            return;
        }
        state.last_status = Some(*status);

        let recording = !matches!(*status, RecordingStatus::Idle);
        let icon = if recording {
            DesktopTrayAssets::recording_icon()
        } else {
            DesktopTrayAssets::product_icon()
        };
        icon_updates.write(TrayIconUpdate::new(icon, !recording));
        item_updates.write(TrayItemUpdate::enabled(
            ITEM_PAUSE,
            matches!(*status, RecordingStatus::Recording),
        ));
        item_updates.write(TrayItemUpdate::enabled(
            ITEM_RESUME,
            matches!(*status, RecordingStatus::Paused),
        ));
        item_updates.write(TrayItemUpdate::enabled(ITEM_FINISH, recording));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

    #[test]
    fn toggle_label_reflects_visibility() {
        assert_eq!(
            DesktopTrayAssets::toggle_label(true, &Locale::from("en-US")),
            "Close Window"
        );
        assert_eq!(
            DesktopTrayAssets::toggle_label(false, &Locale::from("en-US")),
            "Open Window"
        );
        assert_eq!(
            DesktopTrayAssets::toggle_label(false, &Locale::from("ja")),
            "ウインドウを開く"
        );
    }

    #[test]
    fn tray_menu_uses_custom_ftl_overrides_from_resolved_locale() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("en-NZ.ftl"),
            "tray-open-window = Custom Open\ntray-quit = Custom Quit\n",
        )
        .unwrap();
        let locale = Locale::from("en-NZ");
        locale.load_overrides(dir.path());

        let mut app = App::new();
        app.add_message::<TrayItemUpdate>()
            .insert_resource(ResolvedLocale(locale.clone()))
            .add_systems(Update, sync_menu_state);
        app.world_mut().spawn(DesktopTrayState {
            last_any_visible: None,
            last_locale: locale,
            #[cfg(feature = "recording")]
            last_status: None,
        });

        app.world_mut().run_schedule(Update);

        let updates: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<TrayItemUpdate>>()
            .drain()
            .collect();
        assert!(updates.iter().any(|update| {
            update.id == ITEM_TOGGLE && update.label.as_deref() == Some("Custom Open")
        }));
        assert!(updates.iter().any(|update| {
            update.id == ITEM_QUIT && update.label.as_deref() == Some("Custom Quit")
        }));
    }

    #[test]
    fn configure_sets_branch_title_and_build_info_for_non_release_builds() {
        let mut app = App::new();
        app.insert_resource(ResolvedLocale(Locale::from("en-US")))
            .add_systems(Startup, configure);
        app.update();

        let config = app.world().resource::<TrayConfig>().clone();
        let mut items = app.world_mut().query::<&TrayItem>();
        let items: Vec<TrayItem> = items.iter(app.world()).cloned().collect();
        let build_info = items.iter().find(|item| item.id == ITEM_BUILD_INFO);
        let toggle = items.iter().find(|item| item.id == ITEM_TOGGLE).unwrap();

        if env!("VMUX_BUILD_PROFILE") == "release" {
            assert_eq!(config.title, None);
            assert!(build_info.is_none());
            assert!(!toggle.separator_before);
        } else {
            let expected_title = if env!("VMUX_GIT_BRANCH").is_empty() {
                env!("VMUX_GIT_HASH")
            } else {
                env!("VMUX_GIT_BRANCH")
            };
            assert_eq!(config.title.as_deref(), Some(expected_title));
            let info = build_info.expect("non-release tray must include build info header");
            assert!(!info.enabled);
            assert!(info.label.contains(env!("VMUX_BUILD_TITLE")));
            assert!(toggle.separator_before);
        }
    }

    #[test]
    fn tray_selection_routes_through_typed_command_messages() {
        let mut app = App::new();
        app.add_plugins(CommandRuntimePlugin)
            .insert_resource(ResolvedLocale(Locale::from("en-US")))
            .add_message::<TrayItemSelected>()
            .add_message::<ToggleWindowsRequest>()
            .add_message::<HideAllWindowsRequest>()
            .add_message::<ShowAllWindowsRequest>()
            .add_message::<QuitRequest>()
            .add_systems(Startup, configure)
            .add_systems(
                Update,
                forward_selection.in_set(vmux_command::WriteCommandRequests),
            )
            .add_systems(Update, toggle_windows.in_set(ReadCommandRequests));
        #[cfg(feature = "recording")]
        app.add_message::<PauseRecordingRequest>()
            .add_message::<ResumeRecordingRequest>()
            .add_message::<FinishRecordingRequest>()
            .add_message::<CaptureRecordingPauseRequest>()
            .add_message::<CaptureRecordingResumeRequest>()
            .add_message::<CaptureRecordingFinishRequest>()
            .add_systems(Update, forward_recording.in_set(ReadCommandRequests));

        let window = app
            .world_mut()
            .spawn(Window {
                visible: true,
                ..default()
            })
            .id();
        app.update();

        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_TOGGLE.to_string(),
        });
        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_QUIT.to_string(),
        });
        app.update();

        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<HideAllWindowsRequest>>()
                .drain()
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<QuitRequest>>()
                .drain()
                .count(),
            1
        );

        app.world_mut()
            .get_mut::<Window>(window)
            .expect("window")
            .visible = false;
        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_TOGGLE.to_string(),
        });
        #[cfg(feature = "recording")]
        app.world_mut().write_message(TrayItemSelected {
            id: ITEM_PAUSE.to_string(),
        });
        app.update();

        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<ShowAllWindowsRequest>>()
                .drain()
                .count(),
            1
        );
        #[cfg(feature = "recording")]
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<CaptureRecordingPauseRequest>>()
                .drain()
                .count(),
            1
        );
    }
}
