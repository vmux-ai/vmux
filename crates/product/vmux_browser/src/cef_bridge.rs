use bevy::app::{App, Last, Plugin, PostUpdate, Update};
use bevy::ecs::prelude::{
    Add, Commands, Entity, EntityEvent, Has, IntoScheduleConfigs, MessageWriter, NonSend, On,
    Query, Remove, Res, SystemSet, With, World,
};
use bevy::ecs::schedule::ApplyDeferred;
use bevy_cef::prelude::{
    BinHostEmitEvent, BinIpcBlocked, BinIpcEpoch, BinIpcEventRawBuffer, BinIpcNavigationRevision,
    BinIpcSurfaceGeneration, Browsers, UiEventPlugin, UiEventSystems, UiInput,
};
use bevy_cef_core::prelude::CefEmbeddedHost;
use vmux_api::address::{PageAddressPublish, PageAddressRequest};
use vmux_api::space::ProjectActivateRequest;
use vmux_api::{BinEvent, PageReady};
use vmux_ecs::page::{PageActivated, PageManifest};
use vmux_ecs::{
    UiEmitEvent, UiEvent, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision,
    UiIpcPlugin, UiIpcReady, UiIpcSet, UiPageActivated, UiPageReady, UiReceiveRaw, UiStateEmitSet,
    UiStateFlushSet,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CefUiSyncSet;

pub(crate) struct CefUiBridgePlugin;

impl CefUiBridgePlugin {
    pub fn embedded_host(manifest: &PageManifest) -> CefEmbeddedHost {
        CefEmbeddedHost {
            host: manifest.asset_host.to_string(),
            default_document: manifest.default_document(),
        }
    }
}

impl Plugin for CefUiBridgePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<UiIpcPlugin>() {
            app.add_plugins(UiIpcPlugin);
        }
        app.add_plugins(UiEventPlugin::<(
            PageReady,
            PageAddressRequest,
            PageAddressPublish,
        )>::default())
            .add_observer(mirror_blocked_added)
            .add_observer(mirror_blocked_removed)
            .add_observer(forward_page_ready)
            .add_observer(forward_page_activated)
            .add_observer(forward_page_address_publish)
            .add_observer(forward_project_activate)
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
    buffer: Option<Res<BinIpcEventRawBuffer>>,
    mut raw_events: MessageWriter<UiReceiveRaw>,
) {
    let Some(buffer) = buffer else {
        return;
    };
    for event in &buffer.0 {
        if event.id == PageReady::id() {
            continue;
        }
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

fn forward_page_ready(trigger: On<UiInput<PageReady>>, mut commands: Commands) {
    commands.trigger(UiPageReady {
        page: trigger.event().webview,
    });
}

fn forward_page_activated(trigger: On<PageActivated>, mut commands: Commands) {
    commands.trigger(UiPageActivated {
        page: trigger.event().webview(),
    });
}

fn forward_page_address_publish(trigger: On<UiInput<PageAddressPublish>>, mut commands: Commands) {
    commands.trigger(UiEvent {
        page: trigger.event().webview,
        payload: trigger.event().payload.clone(),
    });
}

fn forward_project_activate(trigger: On<UiEvent<ProjectActivateRequest>>, mut commands: Commands) {
    commands.trigger(UiInput {
        webview: trigger.event().page,
        payload: trigger.event().payload.clone(),
    });
}

fn forward_emit(
    trigger: On<UiEmitEvent>,
    browsers: Option<NonSend<Browsers>>,
    cef_targets: Query<(), With<BinIpcSurfaceGeneration>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let target = event.target;
    if !cef_targets.contains(target) {
        return;
    }
    let Some(browsers) = browsers else {
        return;
    };
    if !browsers.can_emit_to(&target) {
        return;
    }
    let bin_event = match (event.typed_payload(), event.typed_encoder()) {
        (Some(typed), Some(encode)) => BinHostEmitEvent::from_typed(
            target,
            event.id,
            event.permission,
            std::sync::Arc::clone(typed),
            encode,
            (event.generation, event.navigation_revision, event.ipc_epoch),
        ),
        _ => BinHostEmitEvent::from_raw(
            target,
            event.id,
            event.permission,
            std::sync::Arc::clone(event.payload()),
            (event.generation, event.navigation_revision, event.ipc_epoch),
        ),
    };
    let receipt = event.receipt.clone();
    commands.queue(move |world: &mut World| {
        let bin_receipt = bin_event.receipt();
        world.trigger(bin_event);
        if bin_receipt.delivered() {
            receipt.mark_delivered();
        }
    });
}

type CefAuthority<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static BinIpcSurfaceGeneration,
        &'static BinIpcNavigationRevision,
        &'static BinIpcEpoch,
        Option<&'static UiIpcGeneration>,
        Option<&'static UiIpcNavigationRevision>,
        Option<&'static UiIpcEpoch>,
        Has<BinIpcBlocked>,
        Has<UiIpcBlocked>,
        Has<UiIpcReady>,
    ),
>;

fn sync_authority(
    targets: CefAuthority,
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
            .and_then(|browsers| browsers.bin_ipc_context(&entity))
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
            .is_some_and(|browsers| browsers.can_emit_to(&entity));
        if can_emit && !ipc_ready {
            commands.entity(entity).try_insert(UiIpcReady);
        } else if !can_emit && ipc_ready {
            commands.entity(entity).try_remove::<UiIpcReady>();
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::prelude::{ResMut, Resource};
    use bevy_cef_core::prelude::BinIpcEventRaw;
    use vmux_api::{UiEventPermissions, UiStateFrame};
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

    fn capture(trigger: On<UiEvent<SampleRequest>>, mut received: ResMut<Received>) {
        received.0.push(trigger.event().value);
    }

    fn capture_emit(trigger: On<BinHostEmitEvent>, mut emitted: ResMut<Emitted>) {
        if trigger.event().id() != SampleState::id() {
            return;
        }
        trigger.event().mark_delivered();
        let frame =
            rkyv::from_bytes::<UiStateFrame<SampleState, SampleState>, rkyv::rancor::Error>(
                trigger.event().payload(),
            )
            .unwrap();
        if let UiStateFrame::Snapshot(state) = frame {
            emitted.0.push(state.value);
        }
    }

    #[test]
    fn cef_inbound_events_bridge_to_ui_ipc_input_with_authority_and_permissions() {
        let mut app = App::new();
        app.add_plugins((CefUiBridgePlugin, UiPlugin::events::<SampleRequest>()))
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
            rkyv::to_bytes::<rkyv::rancor::Error>(&SampleRequest { value })
                .unwrap()
                .into_vec()
        };
        app.insert_resource(BinIpcEventRawBuffer(vec![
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
        app.world_mut().resource_mut::<BinIpcEventRawBuffer>().0 = vec![BinIpcEventRaw {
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
        app.add_plugins((CefUiBridgePlugin, UiPlugin::<SampleState>::default()))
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
        browsers.set_externally_hosted(page);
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
