use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_state::app::StatesPlugin;
use bevy_state::prelude::*;
use vmux_capture::recording::{
    RecordingFinishRequest, RecordingPauseRequest, RecordingResumeRequest, RecordingStatus,
};
use vmux_command::{CommandDefinition, CommandMessageBinding, ReadCommandRequests, ResolvedLocale};
use vmux_i18n::LocalizedText;
use vmux_window::tray::{TrayIconData, TrayIconUpdate, TrayItem, TrayItemUpdate, WindowTraySet};

use crate::tray::{DefaultTrayIcon, LocalizedTrayItem};

const ITEM_PAUSE: &str = "tray_pause_recording";
const ITEM_RESUME: &str = "tray_resume_recording";
const ITEM_FINISH: &str = "tray_finish_recording";

pub(crate) struct RecordingTrayPlugin;

impl Plugin for RecordingTrayPlugin {
    fn build(&self, app: &mut App) {
        app.init_state::<RecordingTrayMode>()
            .add_message::<PauseRecordingRequest>()
            .add_message::<ResumeRecordingRequest>()
            .add_message::<FinishRecordingRequest>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemUpdate>()
            .add_systems(
                Startup,
                contribute_items
                    .after(vmux_setting::SettingsLoadSet)
                    .before(WindowTraySet::Setup),
            )
            .add_systems(PreUpdate, sync_mode)
            .add_systems(OnEnter(RecordingTrayMode::Idle), apply_idle)
            .add_systems(OnEnter(RecordingTrayMode::Recording), apply_recording)
            .add_systems(OnEnter(RecordingTrayMode::Paused), apply_paused)
            .add_systems(
                Update,
                (forward_pause, forward_resume, forward_finish).in_set(ReadCommandRequests),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<StatesPlugin>(),
            "RecordingTrayPlugin requires StatesPlugin"
        );
    }
}

#[vmux_manifest::command::command(decode, ITEM_PAUSE)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct PauseRecordingRequest;

#[vmux_manifest::command::command(decode, ITEM_RESUME)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct ResumeRecordingRequest;

#[vmux_manifest::command::command(decode, ITEM_FINISH)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct FinishRecordingRequest;

#[derive(States, Default, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RecordingTrayMode {
    #[default]
    Idle,
    Recording,
    Paused,
}

impl From<RecordingStatus> for RecordingTrayMode {
    fn from(status: RecordingStatus) -> Self {
        match status {
            RecordingStatus::Idle => Self::Idle,
            RecordingStatus::Recording => Self::Recording,
            RecordingStatus::Paused => Self::Paused,
        }
    }
}

struct RecordingIndicatorIcon;

impl From<RecordingIndicatorIcon> for TrayIconData {
    fn from(_: RecordingIndicatorIcon) -> Self {
        let mut rgba = Vec::with_capacity(16 * 16 * 4);
        let (cx, cy, r) = (7.5_f32, 7.5_f32, 5.5_f32);
        for y in 0..16 {
            for x in 0..16 {
                let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                let px = if dx * dx + dy * dy <= r * r {
                    [224, 38, 38, 255]
                } else {
                    [0, 0, 0, 0]
                };
                rgba.extend_from_slice(&px);
            }
        }
        Self {
            rgba,
            width: 16,
            height: 16,
            ..Default::default()
        }
    }
}

fn contribute_items(locales: Query<&ResolvedLocale>, mut commands: Commands) {
    let locale = locales
        .iter()
        .next()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_default();
    commands.spawn((
        Name::new("Tray item pause"),
        TrayItem {
            id: ITEM_PAUSE.into(),
            label: String::from(LocalizedText(&locale, "tray-pause-recording")),
            enabled: false,
            separator_before: true,
            order: 2,
        },
        LocalizedTrayItem("tray-pause-recording"),
        CommandDefinition {
            id: ITEM_PAUSE.into(),
            label: "Pause Recording".into(),
            group: "Tray".into(),
            hidden: true,
            ..Default::default()
        },
        CommandMessageBinding::<PauseRecordingRequest>::default(),
    ));
    commands.spawn((
        Name::new("Tray item resume"),
        TrayItem {
            id: ITEM_RESUME.into(),
            label: String::from(LocalizedText(&locale, "tray-resume-recording")),
            enabled: false,
            separator_before: false,
            order: 3,
        },
        LocalizedTrayItem("tray-resume-recording"),
        CommandDefinition {
            id: ITEM_RESUME.into(),
            label: "Resume Recording".into(),
            group: "Tray".into(),
            hidden: true,
            ..Default::default()
        },
        CommandMessageBinding::<ResumeRecordingRequest>::default(),
    ));
    commands.spawn((
        Name::new("Tray item finish"),
        TrayItem {
            id: ITEM_FINISH.into(),
            label: String::from(LocalizedText(&locale, "tray-finish-recording")),
            enabled: false,
            separator_before: false,
            order: 4,
        },
        LocalizedTrayItem("tray-finish-recording"),
        CommandDefinition {
            id: ITEM_FINISH.into(),
            label: "Finish Recording".into(),
            group: "Tray".into(),
            hidden: true,
            ..Default::default()
        },
        CommandMessageBinding::<FinishRecordingRequest>::default(),
    ));
}

fn forward_pause(
    mut requests: MessageReader<PauseRecordingRequest>,
    mut out: MessageWriter<RecordingPauseRequest>,
) {
    for _ in requests.read() {
        out.write(RecordingPauseRequest);
    }
}

fn forward_resume(
    mut requests: MessageReader<ResumeRecordingRequest>,
    mut out: MessageWriter<RecordingResumeRequest>,
) {
    for _ in requests.read() {
        out.write(RecordingResumeRequest);
    }
}

fn forward_finish(
    mut requests: MessageReader<FinishRecordingRequest>,
    mut out: MessageWriter<RecordingFinishRequest>,
) {
    for _ in requests.read() {
        out.write(RecordingFinishRequest);
    }
}

fn sync_mode(
    status: Populated<&RecordingStatus>,
    current: Res<State<RecordingTrayMode>>,
    mut next: ResMut<NextState<RecordingTrayMode>>,
) {
    let Ok(status) = status.single() else {
        return;
    };
    let target = RecordingTrayMode::from(*status);
    if target != *current.get() {
        next.set(target);
    }
}

fn apply_idle(
    default_icons: Query<&DefaultTrayIcon>,
    mut icon_updates: MessageWriter<TrayIconUpdate>,
    mut item_updates: MessageWriter<TrayItemUpdate>,
) {
    if let Some(default_icon) = default_icons.iter().next() {
        icon_updates.write(TrayIconUpdate {
            icon: default_icon.data.clone(),
            as_template: default_icon.template,
        });
    }
    for id in [ITEM_PAUSE, ITEM_RESUME, ITEM_FINISH] {
        item_updates.write(TrayItemUpdate {
            id: id.into(),
            label: None,
            enabled: Some(false),
        });
    }
}

fn apply_recording(
    mut icon_updates: MessageWriter<TrayIconUpdate>,
    mut item_updates: MessageWriter<TrayItemUpdate>,
) {
    icon_updates.write(TrayIconUpdate {
        icon: TrayIconData::from(RecordingIndicatorIcon),
        as_template: false,
    });
    for (id, enabled) in [
        (ITEM_PAUSE, true),
        (ITEM_RESUME, false),
        (ITEM_FINISH, true),
    ] {
        item_updates.write(TrayItemUpdate {
            id: id.into(),
            label: None,
            enabled: Some(enabled),
        });
    }
}

fn apply_paused(
    mut icon_updates: MessageWriter<TrayIconUpdate>,
    mut item_updates: MessageWriter<TrayItemUpdate>,
) {
    icon_updates.write(TrayIconUpdate {
        icon: TrayIconData::from(RecordingIndicatorIcon),
        as_template: false,
    });
    for (id, enabled) in [
        (ITEM_PAUSE, false),
        (ITEM_RESUME, true),
        (ITEM_FINISH, true),
    ] {
        item_updates.write(TrayItemUpdate {
            id: id.into(),
            label: None,
            enabled: Some(enabled),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_command::{CommandInvocation, CommandRuntimePlugin};
    use vmux_i18n::Locale;
    use vmux_window::tray::TrayItemSelected;

    #[test]
    fn recording_tray_contribution_routes_pause_command() {
        let mut app = App::new();
        app.add_plugins((StatesPlugin, CommandRuntimePlugin, RecordingTrayPlugin))
            .add_message::<TrayItemSelected>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemUpdate>()
            .add_message::<RecordingPauseRequest>()
            .add_message::<RecordingResumeRequest>()
            .add_message::<RecordingFinishRequest>();
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        app.update();

        app.world_mut()
            .write_message(CommandInvocation::from((Entity::PLACEHOLDER, ITEM_PAUSE)));
        app.update();

        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<RecordingPauseRequest>>()
                .drain()
                .count(),
            1
        );
    }

    #[test]
    fn recording_tray_transitions_emit_icon_and_item_updates_on_enter() {
        let mut app = App::new();
        app.add_plugins((StatesPlugin, CommandRuntimePlugin, RecordingTrayPlugin))
            .add_message::<TrayItemSelected>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemUpdate>()
            .add_message::<RecordingPauseRequest>()
            .add_message::<RecordingResumeRequest>()
            .add_message::<RecordingFinishRequest>();
        app.world_mut().spawn(DefaultTrayIcon {
            data: TrayIconData {
                rgba: vec![0; 16 * 16 * 4],
                width: 16,
                height: 16,
                ..Default::default()
            },
            template: true,
        });
        app.world_mut().spawn(ResolvedLocale(Locale::from("en-US")));
        let status = app.world_mut().spawn(RecordingStatus::Idle).id();
        app.update();
        app.world_mut()
            .resource_mut::<Messages<TrayIconUpdate>>()
            .clear();
        app.world_mut()
            .resource_mut::<Messages<TrayItemUpdate>>()
            .clear();

        *app.world_mut().get_mut::<RecordingStatus>(status).unwrap() = RecordingStatus::Recording;
        app.update();
        assert_eq!(
            *app.world().resource::<State<RecordingTrayMode>>().get(),
            RecordingTrayMode::Recording
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<TrayIconUpdate>>()
                .drain()
                .count(),
            1
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<TrayItemUpdate>>()
                .drain()
                .count(),
            3
        );

        *app.world_mut().get_mut::<RecordingStatus>(status).unwrap() = RecordingStatus::Paused;
        app.update();
        assert_eq!(
            *app.world().resource::<State<RecordingTrayMode>>().get(),
            RecordingTrayMode::Paused
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<TrayIconUpdate>>()
                .drain()
                .count(),
            1
        );

        *app.world_mut().get_mut::<RecordingStatus>(status).unwrap() = RecordingStatus::Idle;
        app.update();
        assert_eq!(
            *app.world().resource::<State<RecordingTrayMode>>().get(),
            RecordingTrayMode::Idle
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<TrayIconUpdate>>()
                .drain()
                .count(),
            1
        );
    }
}
