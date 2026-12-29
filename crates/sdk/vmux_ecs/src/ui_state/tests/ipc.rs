use super::super::*;
use crate::channel::wire::{BinEvent, PageReady};
use crate::ui::{UiEmitEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiSurface};
use bevy_ecs::prelude::Res;
use bevy_ecs::prelude::{Resource, With};
use rkyv::rancor::Error as RkyvError;

#[vmux_macro::ui_state(Default, Eq)]
struct CounterUiState {
    count: i32,
}

#[derive(Resource, Default)]
struct Recorded {
    frames: Vec<UiStateFrame<CounterUiState, CounterUiState>>,
}

fn record_emit(trigger: On<UiEmitEvent>, mut recorded: ResMut<Recorded>) {
    if trigger.event().id != CounterUiState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let frame =
        rkyv::from_bytes::<UiStateFrame<CounterUiState, CounterUiState>, rkyv::rancor::Error>(
            trigger.event().payload.as_ref(),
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

#[vmux_macro::ui_state(Default, Eq)]
struct BannerUiState {
    text: String,
}

#[vmux_macro::ui_event(Eq)]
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
    app.world_mut().spawn(UiSurface::new(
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

fn record_toggle_emit(trigger: On<UiEmitEvent>, mut state: ResMut<ToggleDelivery>) {
    if trigger.event().id != CounterUiState::id() {
        return;
    }
    state.attempts += 1;
    if state.accept {
        trigger.event().receipt.mark_delivered();
        let frame = rkyv::from_bytes::<
            UiStateFrame<CounterUiState, CounterUiState>,
            rkyv::rancor::Error,
        >(trigger.event().payload.as_ref())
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
    app.world_mut().spawn(UiSurface::new(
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

#[vmux_macro::ui_event(Eq)]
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
        .spawn(UiSurface::new(
            "app://rust",
            "Rust Page",
            &[CounterUiState::PERMISSION, BumpEvent::PERMISSION],
        ))
        .id();
    let js_page = app
        .world_mut()
        .spawn(
            UiSurface::new(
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

#[vmux_macro::ui_state(Default, Eq)]
struct LargePayloadUiState {
    items: Vec<String>,
    count: u32,
    selected: Option<String>,
}

type LargePayloadFrame =
    UiStateFrame<LargePayloadUiState, <LargePayloadUiState as UiStateContract>::Update>;

#[derive(Resource, Default)]
struct RecordedLargeFrames {
    frames: Vec<(usize, LargePayloadFrame)>,
}

fn record_large_emit(trigger: On<UiEmitEvent>, mut recorded: ResMut<RecordedLargeFrames>) {
    if trigger.event().id != LargePayloadUiState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    let bytes = trigger.event().payload.as_ref();
    let frame = rkyv::from_bytes::<LargePayloadFrame, RkyvError>(bytes).unwrap();
    recorded.frames.push((bytes.len(), frame));
}

#[test]
fn auto_diff_transmits_only_changed_fields_skips_noops_and_replays_full_snapshot() {
    let mut app = App::new();
    app.add_plugins((UiIpcPlugin, UiStatePlugin::<LargePayloadUiState>::default()))
        .init_resource::<RecordedLargeFrames>()
        .init_resource::<RecordedJson>()
        .add_observer(record_large_emit)
        .add_observer(record_json_emit);

    let binary_page = app
        .world_mut()
        .spawn(UiSurface::new(
            "app://large-binary",
            "Large Binary",
            &[LargePayloadUiState::PERMISSION],
        ))
        .id();
    let json_page = app
        .world_mut()
        .spawn(
            UiSurface::new(
                "http://127.0.0.1:3031/",
                "Large JSON",
                &[LargePayloadUiState::PERMISSION],
            )
            .json(),
        )
        .id();

    let items: Vec<String> = (0..128)
        .map(|index| format!("row-{index:04}-{}", "a".repeat(80)))
        .collect();
    let initial = LargePayloadUiState {
        items: items.clone(),
        count: 1,
        selected: Some("row-0001".to_string()),
    };

    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            binary_page,
            &initial,
        ));
    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            json_page, &initial,
        ));
    app.update();

    let recorded = &app.world().resource::<RecordedLargeFrames>().frames;
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].0 > 10_000);
    assert_eq!(recorded[0].1, UiStateFrame::Snapshot(initial.clone()));
    let json_initial = app.world().resource::<RecordedJson>().0[0].len();
    assert!(json_initial > 10_000);

    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            binary_page,
            &initial,
        ));
    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            json_page, &initial,
        ));
    app.update();
    assert_eq!(
        app.world().resource::<RecordedLargeFrames>().frames.len(),
        1
    );
    assert_eq!(app.world().resource::<RecordedJson>().0.len(), 1);

    let incremented = LargePayloadUiState {
        count: 2,
        ..initial.clone()
    };
    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            binary_page,
            &incremented,
        ));
    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            json_page,
            &incremented,
        ));
    app.update();

    let recorded = &app.world().resource::<RecordedLargeFrames>().frames;
    assert_eq!(recorded.len(), 2);
    assert!(
        recorded[1].0 < 128,
        "expected binary delta IPC < 128 bytes, got {} bytes",
        recorded[1].0
    );
    let UiStateFrame::Updates(ref updates) = recorded[1].1 else {
        panic!("expected updates frame on field mutation");
    };
    assert_eq!(updates.len(), 1);
    assert!(updates[0].items.is_none());
    assert_eq!(updates[0].count, Some(2));
    assert!(updates[0].selected.is_none());
    let reconstructed = LargePayloadUiState::from_updates(Some(initial.clone()), updates.clone());
    assert_eq!(reconstructed, incremented);

    let json_delta = &app.world().resource::<RecordedJson>().0[1];
    assert!(
        json_delta.len() < 128,
        "expected json delta IPC < 128 bytes, got {} bytes: {json_delta}",
        json_delta.len()
    );
    let parsed: serde_json::Value = serde_json::from_str(json_delta).unwrap();
    assert_eq!(parsed["kind"], "updates");
    assert_eq!(parsed["payload"], serde_json::json!([{ "count": 2 }]));

    let cleared = LargePayloadUiState {
        selected: None,
        ..incremented.clone()
    };
    app.world_mut()
        .trigger(UiStateWrite::<LargePayloadUiState>::from_event(
            binary_page,
            &cleared,
        ));
    app.update();
    let recorded = &app.world().resource::<RecordedLargeFrames>().frames;
    assert_eq!(recorded.len(), 3);
    assert!(recorded[2].0 < 128);
    let UiStateFrame::Updates(ref clear_updates) = recorded[2].1 else {
        panic!("expected updates frame on option clear");
    };
    let reconstructed_cleared =
        LargePayloadUiState::from_updates(Some(reconstructed), clear_updates.clone());
    assert_eq!(reconstructed_cleared, cleared);

    app.world_mut().trigger(UiPageReady { page: binary_page });
    app.update();
    let recorded = &app.world().resource::<RecordedLargeFrames>().frames;
    assert_eq!(recorded.len(), 4);
    assert!(recorded[3].0 > 10_000);
    assert_eq!(recorded[3].1, UiStateFrame::Snapshot(cleared));
}
