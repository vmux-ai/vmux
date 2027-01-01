use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::MessageWriter;
use bevy_ecs::prelude::{IntoScheduleConfigs, NonSend, On, Query, Res, ResMut, SystemSet, With};
use bevy_log::warn;
use vmux_api::UiEventPermissions;
use vmux_api::page::{UiPermissionCheck, UiPermissionQuery};
use vmux_ecs::channel::ChannelSender;

use crate::browser_process::page_url;
use crate::core::prelude::{
    BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
    emit_event_bytes, emit_event_raw_json,
};

pub use bin_host_emit::*;
pub use dom_snapshot::*;
pub use history_swipe::*;
pub use host_emit::*;
pub use js_emit::*;
pub use js_raw::*;
use ui_event::BinIpcRawEventPlugin;
pub use ui_event::*;

mod bin_host_emit;
mod dom_snapshot;
mod history_swipe;
mod host_emit;
mod js_emit;
mod js_raw;
mod ui_event;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IpcDrainSet;

pub struct IpcPlugin;

impl Plugin for IpcPlugin {
    fn build(&self, app: &mut App) {
        let (ipc_tx, ipc_rx) = ChannelSender::unbounded();
        let (swipe_tx, swipe_rx) = ChannelSender::bounded(32);
        let (snapshot_tx, snapshot_rx) = ChannelSender::unbounded();
        app.insert_resource(IpcEventRawSender(ipc_tx))
            .insert_resource(IpcEventRawReceiver(ipc_rx.0))
            .init_resource::<IpcEventRawChannel>()
            .insert_resource(HistorySwipeEventSender(swipe_tx))
            .insert_resource(HistorySwipeEventReceiver(swipe_rx.0))
            .insert_resource(SnapshotResultSender(snapshot_tx))
            .insert_resource(SnapshotResultReceiver(snapshot_rx.0))
            .register_type::<HostEmitEvent>()
            .register_type::<BinHostEmitEvent>()
            .add_message::<SnapshotResult>()
            .add_plugins(BinIpcRawEventPlugin)
            .add_observer(host_emit)
            .add_observer(bin_host_emit)
            .add_systems(
                Update,
                (drain_ipc_events.in_set(IpcDrainSet), drain_snapshot_results),
            );
    }
}

fn drain_ipc_events(receiver: ResMut<IpcEventRawReceiver>, mut buffer: ResMut<IpcEventRawChannel>) {
    buffer.0.clear();
    while let Some(event) = receiver.0.try_recv() {
        buffer.0.push(event);
    }
}

fn drain_snapshot_results(
    receiver: Res<SnapshotResultReceiver>,
    mut writer: MessageWriter<SnapshotResult>,
) {
    while let Some(raw) = receiver.0.try_recv() {
        writer.write(SnapshotResult {
            webview: raw.webview,
            request_id: raw.request_id,
            json: raw.json,
        });
    }
}

fn host_emit(trigger: On<HostEmitEvent>, browsers: NonSend<Browsers>) {
    emit_event_raw_json(
        &browsers,
        &trigger.webview,
        trigger.id.clone(),
        &trigger.payload,
    );
}

fn bin_host_emit(
    trigger: On<BinHostEmitEvent>,
    browsers: NonSend<Browsers>,
    blocked: Query<(), With<BinIpcBlocked>>,
    authority: Query<(
        &BinIpcSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
    )>,
    permissions: Query<&UiEventPermissions>,
) {
    if blocked.contains(trigger.webview) {
        return;
    }
    let Ok((surface_generation, navigation_revision, ipc_epoch)) = authority.get(trigger.webview)
    else {
        return;
    };
    if *trigger.event() != (surface_generation.0, navigation_revision.0, ipc_epoch.0) {
        return;
    }
    let Some(page_url) = page_url(&browsers, &trigger.webview) else {
        return;
    };
    if !bool::from(UiPermissionCheck(
        UiPermissionQuery {
            page_url: &page_url,
            permission: trigger.permission,
        },
        permissions.iter(),
    )) {
        warn!(
            "blocked binary host event {} for unexpected page URL {page_url}",
            trigger.id
        );
        return;
    }
    if emit_event_bytes(
        &browsers,
        &trigger.webview,
        trigger.id,
        trigger.as_ref(),
        <(u64, u64, u64)>::from(trigger.event()),
    ) {
        let () = trigger.event().into();
    }
}
