use super::super::*;
use crate::ui::{UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision};
use bevy_ecs::prelude::Res;
use bevy_ecs::prelude::{Resource, With};
use vmux_api::{BinEvent, PageReady};

#[vmux_api::ui_state(Default, Eq)]
struct CounterUiState {
    count: i32,
}

#[derive(Resource, Default)]
struct Recorded {
    frames: Vec<UiStateFrame<CounterUiState, CounterUiState>>,
}

fn record_emit(trigger: On<crate::ui::UiEmitEvent>, mut recorded: ResMut<Recorded>) {
    if trigger.event().id != CounterUiState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let frame =
        rkyv::from_bytes::<UiStateFrame<CounterUiState, CounterUiState>, rkyv::rancor::Error>(
            trigger.event().payload.bytes(),
        )
        .unwrap();
    recorded.frames.push(frame);
}

#[test]
fn ui_state_plugin_emits_and_replays_without_cef() {
    let mut app = App::new();
    app.add_plugins((UiIpcPlugin, UiStatePlugin::<CounterUiState>::default()))
        .init_resource::<Recorded>()
        .add_observer(record_emit);
    let page = app
        .world_mut()
        .spawn((
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            UiIpcReady,
            UiIpcBlocked,
            crate::PageMetadata {
                url: "app://counter".into(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn(UiEventPermissions {
        url: "app://counter",
        owns_subtree: false,
        permissions: &[CounterUiState::PERMISSION],
    });
    app.world_mut()
        .trigger(UiStateWrite::<CounterUiState>::from_event(
            page,
            &CounterUiState { count: 4 },
        ));
    app.update();
    assert!(app.world().resource::<Recorded>().frames.is_empty());

    app.world_mut().entity_mut(page).remove::<UiIpcBlocked>();
    app.update();
    assert_eq!(app.world().resource::<Recorded>().frames.len(), 1);
    assert_eq!(
        app.world().resource::<Recorded>().frames[0],
        UiStateFrame::Snapshot(CounterUiState { count: 4 })
    );

    app.world_mut().trigger(UiPageReady { page });
    app.update();
    assert_eq!(app.world().resource::<Recorded>().frames.len(), 2);
    assert_eq!(
        app.world().resource::<Recorded>().frames[1],
        UiStateFrame::Snapshot(CounterUiState { count: 4 })
    );
}

#[vmux_api::ui_state(Default, Eq)]
struct BannerUiState {
    text: String,
}

#[vmux_api::ui_event(Eq)]
struct BumpEvent {
    delta: i32,
}

#[derive(Resource, Default)]
struct Bumped(Vec<i32>);

fn on_bump(trigger: On<crate::ui::UiEvent<BumpEvent>>, mut bumped: ResMut<Bumped>) {
    bumped.0.push(trigger.event().delta);
}

#[test]
fn ui_plugin_registers_states_and_events_together() {
    let mut app = App::new();
    app.add_plugins((
        UiIpcPlugin,
        UiPlugin::<(CounterUiState, BannerUiState), (BumpEvent,)>::default(),
    ))
    .init_resource::<Recorded>()
    .init_resource::<Bumped>()
    .add_observer(record_emit)
    .add_observer(on_bump);
    let page = app
        .world_mut()
        .spawn((
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            UiIpcReady,
            crate::PageMetadata {
                url: "app://unified".into(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn(UiEventPermissions {
        url: "app://unified",
        owns_subtree: false,
        permissions: &[
            CounterUiState::PERMISSION,
            BannerUiState::PERMISSION,
            BumpEvent::PERMISSION,
        ],
    });
    app.world_mut()
        .trigger(UiStateWrite::<CounterUiState>::from_event(
            page,
            &CounterUiState { count: 9 },
        ));
    app.world_mut()
        .write_message(crate::ui::UiReceiveRaw::from_event(
            page,
            "app://unified",
            (1, 1, 1),
            &BumpEvent { delta: 3 },
        ));
    app.update();
    assert_eq!(
        app.world().resource::<Recorded>().frames,
        vec![UiStateFrame::Snapshot(CounterUiState { count: 9 })]
    );
    assert_eq!(app.world().resource::<Bumped>().0, vec![3]);
}

#[derive(Resource)]
struct DesiredCount(i32);

fn sync_counter(
    desired: Res<DesiredCount>,
    pages: Query<Entity, With<UiIpcReady>>,
    mut writer: UiStateWriter<CounterUiState>,
) {
    writer.sync_all(pages, &CounterUiState { count: desired.0 });
}

#[test]
fn sync_skips_unchanged_snapshots_and_pushes_on_change() {
    let mut app = App::new();
    app.add_plugins((UiIpcPlugin, UiPlugin::<CounterUiState>::default()))
        .init_resource::<Recorded>()
        .add_observer(record_emit);
    app.world_mut().spawn(crate::ui::UiSurface::new(
        "app://sync",
        "Sync",
        &[CounterUiState::PERMISSION],
    ));

    app.insert_resource(DesiredCount(1))
        .add_systems(bevy_app::Update, sync_counter);
    app.update();
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Recorded>().frames.len(), 1);
    assert_eq!(
        app.world().resource::<Recorded>().frames[0],
        UiStateFrame::Snapshot(CounterUiState { count: 1 })
    );

    app.world_mut().resource_mut::<DesiredCount>().0 = 2;
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Recorded>().frames.len(), 2);
    assert_eq!(
        app.world().resource::<Recorded>().frames[1],
        UiStateFrame::Updates(vec![CounterUiState { count: 2 }])
    );
}

#[derive(Resource, Default)]
struct ToggleDelivery {
    accept: bool,
    attempts: usize,
    delivered: Vec<UiStateFrame<CounterUiState, CounterUiState>>,
}

fn record_toggle_emit(trigger: On<crate::ui::UiEmitEvent>, mut state: ResMut<ToggleDelivery>) {
    if trigger.event().id != CounterUiState::id() {
        return;
    }
    state.attempts += 1;
    if state.accept {
        trigger.event().receipt.mark_delivered();
        let frame = rkyv::from_bytes::<
            UiStateFrame<CounterUiState, CounterUiState>,
            rkyv::rancor::Error,
        >(trigger.event().payload.bytes())
        .unwrap();
        state.delivered.push(frame);
    }
}

#[test]
fn sync_rearms_delivery_after_retry_exhaustion() {
    let mut app = App::new();
    app.add_plugins((UiIpcPlugin, UiPlugin::<CounterUiState>::default()))
        .init_resource::<ToggleDelivery>()
        .insert_resource(DesiredCount(5))
        .add_observer(record_toggle_emit)
        .add_systems(bevy_app::Update, sync_counter);
    app.world_mut().spawn(crate::ui::UiSurface::new(
        "app://retry",
        "Retry",
        &[CounterUiState::PERMISSION],
    ));

    for _ in 0..3 {
        app.update();
    }
    assert_eq!(app.world().resource::<ToggleDelivery>().attempts, 3);
    assert!(
        app.world()
            .resource::<ToggleDelivery>()
            .delivered
            .is_empty()
    );

    app.world_mut().resource_mut::<ToggleDelivery>().accept = true;
    app.update();
    assert_eq!(
        app.world().resource::<ToggleDelivery>().delivered,
        vec![UiStateFrame::Snapshot(CounterUiState { count: 5 })]
    );
}

#[vmux_api::ui_event(Eq)]
struct ResetEvent;

#[derive(Resource, Default)]
struct RecordedJson(Vec<String>);

#[derive(Resource, Default)]
struct ResetCount(usize);

fn record_json_emit(trigger: On<crate::ui::UiEmitJsonEvent>, mut recorded: ResMut<RecordedJson>) {
    trigger.event().receipt.mark_delivered();
    recorded.0.push(trigger.event().json.clone());
}

fn on_reset(_: On<crate::ui::UiEvent<ResetEvent>>, mut count: ResMut<ResetCount>) {
    count.0 += 1;
}

#[test]
fn ui_plugin_switches_between_binary_and_json_per_surface() {
    let mut app = App::new();
    app.add_plugins((
        UiIpcPlugin,
        UiPlugin::<CounterUiState, (BumpEvent, ResetEvent)>::default(),
    ))
    .init_resource::<Recorded>()
    .init_resource::<RecordedJson>()
    .init_resource::<Bumped>()
    .init_resource::<ResetCount>()
    .add_observer(record_emit)
    .add_observer(record_json_emit)
    .add_observer(on_bump)
    .add_observer(on_reset);
    let rust_page = app
        .world_mut()
        .spawn(crate::ui::UiSurface::new(
            "app://rust",
            "Rust Page",
            &[CounterUiState::PERMISSION, BumpEvent::PERMISSION],
        ))
        .id();
    let js_page = app
        .world_mut()
        .spawn(
            crate::ui::UiSurface::new(
                "http://127.0.0.1:3030/",
                "JS Page",
                &[
                    CounterUiState::PERMISSION,
                    BumpEvent::PERMISSION,
                    ResetEvent::PERMISSION,
                    PageReady::PERMISSION,
                ],
            )
            .json(),
        )
        .id();

    app.world_mut()
        .trigger(UiStateWrite::<CounterUiState>::from_event(
            rust_page,
            &CounterUiState { count: 1 },
        ));
    app.world_mut()
        .trigger(UiStateWrite::<CounterUiState>::from_event(
            js_page,
            &CounterUiState { count: 7 },
        ));
    app.update();

    assert_eq!(
        app.world().resource::<Recorded>().frames,
        vec![UiStateFrame::Snapshot(CounterUiState { count: 1 })]
    );
    let emitted = &app.world().resource::<RecordedJson>().0;
    assert_eq!(emitted.len(), 1);
    let parsed: serde_json::Value = serde_json::from_str(&emitted[0]).unwrap();
    assert_eq!(parsed["id"], CounterUiState::id());
    assert_eq!(parsed["version"], 1);
    assert_eq!(parsed["kind"], "snapshot");
    assert_eq!(parsed["payload"]["count"], 7);

    app.world_mut()
        .write_message(crate::ui::UiReceiveRaw::from_json(
            js_page,
            "http://127.0.0.1:3030/",
            (1, 1, 1),
            BumpEvent::id(),
            r#"{"delta":5}"#,
        ));
    app.world_mut()
        .write_message(crate::ui::UiReceiveRaw::from_json(
            js_page,
            "https://evil.example/",
            (1, 1, 1),
            BumpEvent::id(),
            r#"{"delta":99}"#,
        ));
    app.world_mut()
        .write_message(crate::ui::UiReceiveRaw::from_json(
            js_page,
            "http://127.0.0.1:3030/",
            (1, 1, 1),
            ResetEvent::id(),
            "{}",
        ));
    app.world_mut()
        .write_message(crate::ui::UiReceiveRaw::from_json(
            js_page,
            "http://127.0.0.1:3030/",
            (1, 1, 1),
            PageReady::id(),
            "{}",
        ));
    app.update();

    assert_eq!(app.world().resource::<Bumped>().0, vec![5]);
    assert_eq!(app.world().resource::<ResetCount>().0, 1);
    assert_eq!(app.world().resource::<RecordedJson>().0.len(), 2);
}
