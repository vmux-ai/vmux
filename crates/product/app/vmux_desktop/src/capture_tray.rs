use bevy::prelude::*;
use vmux_capture::recording::{
    CaptureRecordingFinishRequest, CaptureRecordingPauseRequest, CaptureRecordingResumeRequest,
    RecordingStatus,
};
use vmux_command::{CommandDefinition, ReadCommandRequests, ResolvedLocale};
use vmux_i18n::Locale;
use vmux_window::tray::{TrayIconData, TrayIconUpdate, TrayItem, TrayItemUpdate, TraySet};

use crate::tray::{DefaultTrayIcon, LocalizedTrayItem};

const ITEM_PAUSE: &str = "tray_pause_recording";
const ITEM_RESUME: &str = "tray_resume_recording";
const ITEM_FINISH: &str = "tray_finish_recording";

pub(crate) struct RecordingTrayPlugin;

impl Plugin for RecordingTrayPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PauseRecordingRequest>()
            .add_message::<ResumeRecordingRequest>()
            .add_message::<FinishRecordingRequest>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemUpdate>()
            .add_systems(
                Startup,
                contribute_items
                    .after(vmux_setting::SettingsLoadSet)
                    .before(TraySet::Setup),
            )
            .add_systems(
                Update,
                (forward_pause, forward_resume, forward_finish).in_set(ReadCommandRequests),
            )
            .add_systems(Update, sync_recording.before(TraySet::Apply));
    }
}

#[vmux_command::command(decode, ITEM_PAUSE)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct PauseRecordingRequest;

#[vmux_command::command(decode, ITEM_RESUME)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct ResumeRecordingRequest;

#[vmux_command::command(decode, ITEM_FINISH)]
#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
struct FinishRecordingRequest;

#[derive(Component, Default)]
struct RecordingTrayState {
    last_status: Option<RecordingStatus>,
}

fn contribute_items(locale: Option<Res<ResolvedLocale>>, mut commands: Commands) {
    let locale = locale
        .as_deref()
        .map(|resolved| resolved.0.clone())
        .unwrap_or_else(Locale::preferred);
    commands.spawn((
        Name::new("Tray item pause"),
        TrayItem::new(
            ITEM_PAUSE,
            locale.translate("tray-pause-recording"),
            false,
            2,
        )
        .with_separator_before(),
        LocalizedTrayItem("tray-pause-recording"),
        CommandDefinition::new(ITEM_PAUSE, "Pause Recording", "Tray")
            .hidden()
            .native_menu(false)
            .message::<PauseRecordingRequest>(),
    ));
    commands.spawn((
        Name::new("Tray item resume"),
        TrayItem::new(
            ITEM_RESUME,
            locale.translate("tray-resume-recording"),
            false,
            3,
        ),
        LocalizedTrayItem("tray-resume-recording"),
        CommandDefinition::new(ITEM_RESUME, "Resume Recording", "Tray")
            .hidden()
            .native_menu(false)
            .message::<ResumeRecordingRequest>(),
    ));
    commands.spawn((
        Name::new("Tray item finish"),
        TrayItem::new(
            ITEM_FINISH,
            locale.translate("tray-finish-recording"),
            false,
            4,
        ),
        LocalizedTrayItem("tray-finish-recording"),
        CommandDefinition::new(ITEM_FINISH, "Finish Recording", "Tray")
            .hidden()
            .native_menu(false)
            .message::<FinishRecordingRequest>(),
    ));
    commands.spawn((
        Name::new("Recording tray state"),
        RecordingTrayState::default(),
    ));
}

fn forward_pause(
    mut requests: MessageReader<PauseRecordingRequest>,
    mut out: MessageWriter<CaptureRecordingPauseRequest>,
) {
    for _ in requests.read() {
        out.write(CaptureRecordingPauseRequest);
    }
}

fn forward_resume(
    mut requests: MessageReader<ResumeRecordingRequest>,
    mut out: MessageWriter<CaptureRecordingResumeRequest>,
) {
    for _ in requests.read() {
        out.write(CaptureRecordingResumeRequest);
    }
}

fn forward_finish(
    mut requests: MessageReader<FinishRecordingRequest>,
    mut out: MessageWriter<CaptureRecordingFinishRequest>,
) {
    for _ in requests.read() {
        out.write(CaptureRecordingFinishRequest);
    }
}

fn sync_recording(
    mut state: Single<&mut RecordingTrayState>,
    status: Query<&RecordingStatus>,
    default_icon: Option<Res<DefaultTrayIcon>>,
    mut icon_updates: MessageWriter<TrayIconUpdate>,
    mut item_updates: MessageWriter<TrayItemUpdate>,
) {
    let Ok(status) = status.single() else {
        return;
    };
    if state.last_status == Some(*status) {
        return;
    }
    state.last_status = Some(*status);

    let recording = !matches!(*status, RecordingStatus::Idle);
    if recording {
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
        icon_updates.write(TrayIconUpdate::new(
            TrayIconData::from_rgba(rgba, 16, 16),
            false,
        ));
    } else if let Some(default_icon) = default_icon {
        icon_updates.write(TrayIconUpdate::new(
            default_icon.data.clone(),
            default_icon.template,
        ));
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::message::Messages;
    use vmux_command::{CommandInvocation, CommandRuntimePlugin};
    use vmux_i18n::Locale;
    use vmux_window::tray::TrayItemSelected;

    #[test]
    fn recording_tray_contribution_routes_pause_command() {
        let mut app = App::new();
        app.add_plugins((CommandRuntimePlugin, RecordingTrayPlugin))
            .insert_resource(ResolvedLocale(Locale::from("en-US")))
            .add_message::<TrayItemSelected>()
            .add_message::<TrayIconUpdate>()
            .add_message::<TrayItemUpdate>()
            .add_message::<CaptureRecordingPauseRequest>()
            .add_message::<CaptureRecordingResumeRequest>()
            .add_message::<CaptureRecordingFinishRequest>();
        app.update();

        app.world_mut()
            .write_message(CommandInvocation::new(Entity::PLACEHOLDER, ITEM_PAUSE));
        app.update();

        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<CaptureRecordingPauseRequest>>()
                .drain()
                .count(),
            1
        );
    }
}
