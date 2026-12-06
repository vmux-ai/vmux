use bevy::prelude::*;

use crate::runtime::{HideAllWindowsRequest, QuitRequest, ShowAllWindowsRequest};
#[cfg(feature = "recording")]
use vmux_capture::recording::{
    CaptureRecordingFinishRequest, CaptureRecordingPauseRequest, CaptureRecordingResumeRequest,
    RecordingStatus,
};
use vmux_layout::settings::ResolvedLocale;
use vmux_menu::MenuSet;
#[cfg(feature = "recording")]
use vmux_tray::TrayIconUpdate;
use vmux_tray::{TrayConfig, TrayIconData, TrayItem, TrayItemSelected, TrayItemUpdate, TraySet};
use vmux_ui::i18n::Locale;

const ITEM_TOGGLE: &str = "toggle";
const ITEM_QUIT: &str = "quit";
#[cfg(feature = "recording")]
const ITEM_PAUSE: &str = "pause";
#[cfg(feature = "recording")]
const ITEM_RESUME: &str = "resume";
#[cfg(feature = "recording")]
const ITEM_FINISH: &str = "finish";

pub(crate) struct TrayPlugin;

impl Plugin for TrayPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_tray::TrayPlugin::default())
            .add_systems(
                Startup,
                configure
                    .after(vmux_setting::SettingsLoadSet)
                    .before(TraySet::Setup),
            )
            .add_systems(
                Update,
                handle_selection
                    .in_set(MenuSet::Dispatch)
                    .after(TraySet::Dispatch),
            )
            .add_systems(
                Update,
                (sync_menu_state, sync_recording).before(TraySet::Apply),
            );
    }
}

#[derive(Component)]
struct DesktopTrayState {
    last_any_visible: Option<bool>,
    last_locale: Locale,
    #[cfg(feature = "recording")]
    last_status: Option<RecordingStatus>,
}

impl DesktopTrayState {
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
    let config = TrayConfig {
        tooltip: vmux_profile::Product::name().into(),
        icon: DesktopTrayState::product_icon(),
        icon_as_template: true,
    };
    commands.insert_resource(config);
    commands.spawn((
        Name::new("Tray item toggle"),
        TrayItem {
            id: ITEM_TOGGLE.into(),
            label: DesktopTrayState::toggle_label(true, &locale),
            enabled: true,
            separator_before: false,
            order: 0,
        },
    ));
    #[cfg(feature = "recording")]
    {
        commands.spawn((
            Name::new("Tray item pause"),
            TrayItem {
                id: ITEM_PAUSE.into(),
                label: locale.translate("tray-pause-recording"),
                enabled: false,
                separator_before: true,
                order: 1,
            },
        ));
        commands.spawn((
            Name::new("Tray item resume"),
            TrayItem {
                id: ITEM_RESUME.into(),
                label: locale.translate("tray-resume-recording"),
                enabled: false,
                separator_before: false,
                order: 2,
            },
        ));
        commands.spawn((
            Name::new("Tray item finish"),
            TrayItem {
                id: ITEM_FINISH.into(),
                label: locale.translate("tray-finish-recording"),
                enabled: false,
                separator_before: false,
                order: 3,
            },
        ));
    }
    commands.spawn((
        Name::new("Tray item quit"),
        TrayItem {
            id: ITEM_QUIT.into(),
            label: locale.translate("tray-quit"),
            enabled: true,
            separator_before: true,
            order: 4,
        },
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

fn handle_selection(
    mut selections: MessageReader<TrayItemSelected>,
    windows: Query<&Window>,
    mut hide_windows: MessageWriter<HideAllWindowsRequest>,
    mut show_windows: MessageWriter<ShowAllWindowsRequest>,
    mut quit: MessageWriter<QuitRequest>,
    #[cfg(feature = "recording")] mut pause_requests: MessageWriter<CaptureRecordingPauseRequest>,
    #[cfg(feature = "recording")] mut resume_requests: MessageWriter<CaptureRecordingResumeRequest>,
    #[cfg(feature = "recording")] mut finish_requests: MessageWriter<CaptureRecordingFinishRequest>,
) {
    for selection in selections.read() {
        match selection.id.as_str() {
            ITEM_TOGGLE => {
                if windows.iter().any(|window| window.visible) {
                    hide_windows.write(HideAllWindowsRequest);
                } else {
                    show_windows.write(ShowAllWindowsRequest);
                }
            }
            ITEM_QUIT => {
                quit.write(QuitRequest);
            }
            #[cfg(feature = "recording")]
            ITEM_PAUSE => {
                pause_requests.write(CaptureRecordingPauseRequest);
            }
            #[cfg(feature = "recording")]
            ITEM_RESUME => {
                resume_requests.write(CaptureRecordingResumeRequest);
            }
            #[cfg(feature = "recording")]
            ITEM_FINISH => {
                finish_requests.write(CaptureRecordingFinishRequest);
            }
            _ => {}
        }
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
    updates.write(TrayItemUpdate {
        id: ITEM_TOGGLE.into(),
        label: Some(DesktopTrayState::toggle_label(any_visible, &locale.0)),
        enabled: None,
    });
    updates.write(TrayItemUpdate {
        id: ITEM_QUIT.into(),
        label: Some(locale.0.translate("tray-quit")),
        enabled: None,
    });
    #[cfg(feature = "recording")]
    {
        updates.write(TrayItemUpdate {
            id: ITEM_PAUSE.into(),
            label: Some(locale.0.translate("tray-pause-recording")),
            enabled: None,
        });
        updates.write(TrayItemUpdate {
            id: ITEM_RESUME.into(),
            label: Some(locale.0.translate("tray-resume-recording")),
            enabled: None,
        });
        updates.write(TrayItemUpdate {
            id: ITEM_FINISH.into(),
            label: Some(locale.0.translate("tray-finish-recording")),
            enabled: None,
        });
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
            DesktopTrayState::recording_icon()
        } else {
            DesktopTrayState::product_icon()
        };
        icon_updates.write(TrayIconUpdate {
            icon,
            as_template: !recording,
        });
        item_updates.write(TrayItemUpdate {
            id: ITEM_PAUSE.into(),
            label: None,
            enabled: Some(matches!(*status, RecordingStatus::Recording)),
        });
        item_updates.write(TrayItemUpdate {
            id: ITEM_RESUME.into(),
            label: None,
            enabled: Some(matches!(*status, RecordingStatus::Paused)),
        });
        item_updates.write(TrayItemUpdate {
            id: ITEM_FINISH.into(),
            label: None,
            enabled: Some(recording),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;

    #[test]
    fn toggle_label_reflects_visibility() {
        assert_eq!(
            DesktopTrayState::toggle_label(true, &Locale::from("en-US")),
            "Close Window"
        );
        assert_eq!(
            DesktopTrayState::toggle_label(false, &Locale::from("en-US")),
            "Open Window"
        );
        assert_eq!(
            DesktopTrayState::toggle_label(false, &Locale::from("ja")),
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
}
