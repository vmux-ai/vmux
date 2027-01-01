use std::sync::Arc;

use bevy_app::{App, Last, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::{
    Add, Commands, Entity, EntityEvent, Has, If, IntoScheduleConfigs, MessageWriter, NonSend, On,
    Populated, Query, Remove, Res, SystemSet, With, World,
};
use bevy_ecs::schedule::ApplyDeferred;
#[cfg(test)]
use vmux_api::BinEvent;
use vmux_api::address::PageAddressRequest;
#[cfg(test)]
use vmux_cef::prelude::set_externally_hosted;
use vmux_cef::prelude::{
    BinHostEmitEvent, BinIpcBlocked, BinIpcEpoch, BinIpcEventRawChannel, BinIpcNavigationRevision,
    BinIpcSurfaceGeneration, Browsers, UiEventSystems, bin_ipc_context, can_emit_to,
};
#[cfg(test)]
use vmux_ecs::UiIpcPlugin;
use vmux_ecs::page::PageActivated;
use vmux_ecs::{
    UiEmitEvent, UiIpcBlocked, UiIpcEpoch, UiIpcEventPlugin, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcReady, UiIpcSet, UiPageActivated, UiReceiveRaw, UiStateEmitSet,
    UiStateFlushSet, UiWireFormat,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CefUiSyncSet;

pub(crate) struct CefUiBridgePlugin;

impl Plugin for CefUiBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(PageAddressRequest,)>::default())
            .add_observer(mirror_blocked_added)
            .add_observer(mirror_blocked_removed)
            .add_observer(forward_page_activated)
            .add_observer(forward_emit)
            .add_systems(
                Update,
                (sync_authority, ApplyDeferred, forward_inbound)
                    .chain()
                    .after(UiEventSystems::Drain)
                    .in_set(UiIpcSet::Sync),
            )
            .add_systems(
                Last,
                (sync_authority, ApplyDeferred)
                    .chain()
                    .in_set(CefUiSyncSet)
                    .before(UiStateEmitSet),
            )
            .add_systems(
                PostUpdate,
                (sync_authority, ApplyDeferred)
                    .chain()
                    .in_set(CefUiSyncSet)
                    .before(UiStateFlushSet),
            );
    }
}

fn forward_inbound(
    If(buffer): If<Res<BinIpcEventRawChannel>>,
    mut raw_events: MessageWriter<UiReceiveRaw>,
) {
    for event in &buffer.0 {
        let (Some(generation), Some(navigation_revision), Some(ipc_epoch)) = (
            event.surface_generation,
            event.navigation_revision,
            event.ipc_epoch,
        ) else {
            continue;
        };
        raw_events.write(UiReceiveRaw {
            page: event.webview,
            id: event.id.clone(),
            payload: event.payload.clone(),
            format: UiWireFormat::Binary,
            page_url: event.page_url.clone(),
            generation,
            navigation_revision,
            ipc_epoch,
        });
    }
}

fn mirror_blocked_added(trigger: On<Add<BinIpcBlocked>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_insert(UiIpcBlocked);
}

fn mirror_blocked_removed(trigger: On<Remove<BinIpcBlocked>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<UiIpcBlocked>();
}

fn forward_page_activated(trigger: On<PageActivated>, mut commands: Commands) {
    commands.trigger(UiPageActivated {
        page: trigger.event().webview,
    });
}

fn forward_emit(
    trigger: On<UiEmitEvent>,
    If(browsers): If<NonSend<Browsers>>,
    cef_targets: Query<(), With<BinIpcSurfaceGeneration>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let target = event.target;
    if !cef_targets.contains(target) || !can_emit_to(&browsers, &target) {
        return;
    }
    let bin_event = match &event.payload.typed {
        Some((typed, encode)) => BinHostEmitEvent::from((
            target,
            event.id,
            event.permission,
            Arc::clone(typed),
            *encode,
            (event.generation, event.navigation_revision, event.ipc_epoch),
        )),
        None => BinHostEmitEvent::from((
            target,
            event.id,
            event.permission,
            Arc::from(&event.payload),
            (event.generation, event.navigation_revision, event.ipc_epoch),
        )),
    };
    let receipt = event.receipt.clone();
    commands.queue(move |world: &mut World| {
        let bin_receipt = bin_event.receipt.clone();
        world.trigger(bin_event);
        if bool::from(&bin_receipt) {
            receipt.mark_delivered();
        }
    });
}

fn sync_authority(
    targets: Populated<(
        Entity,
        &BinIpcSurfaceGeneration,
        &BinIpcNavigationRevision,
        &BinIpcEpoch,
        Option<&UiIpcGeneration>,
        Option<&UiIpcNavigationRevision>,
        Option<&UiIpcEpoch>,
        Has<BinIpcBlocked>,
        Has<UiIpcBlocked>,
        Has<UiIpcReady>,
    )>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    for (
        entity,
        bin_gen,
        bin_rev,
        bin_epoch,
        cur_gen,
        cur_rev,
        cur_epoch,
        bin_blocked,
        ipc_blocked,
        ipc_ready,
    ) in &targets
    {
        let (live_gen, live_rev, live_epoch) = browsers
            .as_ref()
            .and_then(|browsers| bin_ipc_context(browsers, &entity))
            .unwrap_or((bin_gen.0, bin_rev.0, bin_epoch.0));
        if cur_gen.is_none_or(|value| value.0 != live_gen)
            || cur_rev.is_none_or(|value| value.0 != live_rev)
            || cur_epoch.is_none_or(|value| value.0 != live_epoch)
        {
            commands.entity(entity).try_insert((
                UiIpcGeneration(live_gen),
                UiIpcNavigationRevision(live_rev),
                UiIpcEpoch(live_epoch),
            ));
        }
        if bin_blocked && !ipc_blocked {
            commands.entity(entity).try_insert(UiIpcBlocked);
        } else if !bin_blocked && ipc_blocked {
            commands.entity(entity).try_remove::<UiIpcBlocked>();
        }
        let can_emit = browsers
            .as_ref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity));
        if can_emit && !ipc_ready {
            commands.entity(entity).try_insert(UiIpcReady);
        } else if !can_emit && ipc_ready {
            commands.entity(entity).try_remove::<UiIpcReady>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::prelude::{ResMut, Resource};
    use rkyv::rancor;
    use vmux_api::{UiEventPermissions, UiStateFrame};
    use vmux_cef::core::prelude::BinIpcEventRaw;
    use vmux_ecs::{PageMetadata, UiPlugin, UiStateWrite};

    use super::*;

    #[vmux_api::ui_event(Eq)]
    struct SampleRequest {
        value: u32,
    }

    #[vmux_api::ui_state(Default, Eq)]
    struct SampleState {
        value: u32,
    }

    #[derive(Resource, Default)]
    struct Received(Vec<u32>);

    #[derive(Resource, Default)]
    struct Emitted(Vec<u32>);

    fn capture(trigger: On<vmux_ecs::UiEvent<SampleRequest>>, mut received: ResMut<Received>) {
        received.0.push(trigger.event().value);
    }

    fn capture_emit(trigger: On<BinHostEmitEvent>, mut emitted: ResMut<Emitted>) {
        if trigger.event().id != SampleState::id() {
            return;
        }
        let () = trigger.event().into();
        let frame = rkyv::from_bytes::<UiStateFrame<SampleState, SampleState>, rancor::Error>(
            trigger.event().as_ref(),
        )
        .unwrap();
        if let UiStateFrame::Snapshot(state) = frame {
            emitted.0.push(state.value);
        }
    }

    #[test]
    fn cef_inbound_events_bridge_to_ui_ipc_input_with_authority_and_permissions() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            CefUiBridgePlugin,
            UiPlugin::events::<SampleRequest>(),
        ))
        .init_resource::<Received>()
        .add_observer(capture);
        let page = app
            .world_mut()
            .spawn((
                BinIpcSurfaceGeneration(2),
                BinIpcNavigationRevision(5),
                BinIpcEpoch(3),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "git://",
            owns_subtree: true,
            permissions: &[SampleRequest::PERMISSION],
        });
        let encode = |value: u32| {
            rkyv::to_bytes::<rancor::Error>(&SampleRequest { value })
                .unwrap()
                .into_vec()
        };
        app.insert_resource(BinIpcEventRawChannel(vec![
            BinIpcEventRaw {
                webview: page,
                page_url: "git:///repo".into(),
                surface_generation: Some(2),
                navigation_revision: Some(5),
                ipc_epoch: Some(3),
                id: SampleRequest::id().into(),
                payload: encode(11),
            },
            BinIpcEventRaw {
                webview: page,
                page_url: "git:///repo".into(),
                surface_generation: Some(2),
                navigation_revision: Some(4),
                ipc_epoch: Some(3),
                id: SampleRequest::id().into(),
                payload: encode(99),
            },
            BinIpcEventRaw {
                webview: page,
                page_url: "vmux://denied/".into(),
                surface_generation: Some(2),
                navigation_revision: Some(5),
                ipc_epoch: Some(3),
                id: SampleRequest::id().into(),
                payload: encode(77),
            },
        ]));
        app.update();
        assert_eq!(app.world().resource::<Received>().0, vec![11]);

        app.world_mut().entity_mut(page).insert(BinIpcBlocked);
        app.world_mut().resource_mut::<BinIpcEventRawChannel>().0 = vec![BinIpcEventRaw {
            webview: page,
            page_url: "git:///repo".into(),
            surface_generation: Some(2),
            navigation_revision: Some(5),
            ipc_epoch: Some(3),
            id: SampleRequest::id().into(),
            payload: encode(22),
        }];
        app.update();
        assert_eq!(app.world().resource::<Received>().0, vec![11]);
    }

    #[test]
    fn cef_outbound_ui_state_bridges_to_bin_host_emit_event() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            CefUiBridgePlugin,
            UiPlugin::<SampleState>::default(),
        ))
        .init_resource::<Emitted>()
        .add_observer(capture_emit);
        let page = app
            .world_mut()
            .spawn((
                BinIpcSurfaceGeneration(1),
                BinIpcNavigationRevision(1),
                BinIpcEpoch(1),
                PageMetadata {
                    url: "vmux://sample/".into(),
                    ..Default::default()
                },
            ))
            .id();
        let mut browsers = Browsers::default();
        set_externally_hosted(&mut browsers, page);
        app.world_mut().insert_non_send(browsers);
        app.world_mut().spawn(UiEventPermissions {
            url: "vmux://sample/",
            owns_subtree: false,
            permissions: &[SampleState::PERMISSION],
        });
        app.world_mut()
            .trigger(UiStateWrite::<SampleState>::from_event(
                page,
                &SampleState { value: 42 },
            ));
        app.update();
        assert_eq!(app.world().resource::<Emitted>().0, vec![42]);
    }
}
