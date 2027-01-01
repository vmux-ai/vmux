#![cfg(feature = "host")]

use bevy_app::{App, PostUpdate};
use bevy_ecs::prelude::{
    Component, DetectChanges, Entity, IntoScheduleConfigs, On, Query, Ref, ResMut, Resource,
};
use rkyv::rancor;
use vmux_api::{BinEvent, UiStateFrame};
use vmux_ecs::{
    PageMetadata, UiEmitEvent, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady,
    UiState, UiStatePlugin,
};
use vmux_page::{ExtractUiStatePlugin, ExtractUiStateSet, Page, PagePlugin};
use vmux_test::TestCorePlugins;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct HostCounter {
    count: i32,
    label: String,
    host_only_revision: u32,
}

#[vmux_api::ui_state(Default, Eq)]
struct CounterUiState {
    count: i32,
    label: String,
}

impl From<&HostCounter> for CounterUiState {
    fn from(source: &HostCounter) -> Self {
        Self {
            count: source.count,
            label: source.label.clone(),
        }
    }
}

type CounterFrame = UiStateFrame<CounterUiState, <CounterUiState as vmux_api::UiState>::Update>;

#[derive(Resource, Default)]
struct DeliveredEmits(Vec<(Entity, CounterFrame)>);

#[derive(Resource, Default)]
struct ObservedWrites(usize);

fn empty_view() -> dioxus_core::Element {
    dioxus_core::VNode::empty()
}

static EXTRACT_PAGE: Page = Page {
    url: "app://extract-counter/",
    component: empty_view,
    title: "Extract Counter",
    permissions: vmux_page::ContractBinding::<CounterUiState, ()>::PERMISSIONS,
    contract: vmux_page::ContractBinding::<CounterUiState, ()>::INSTALL,
    ..Page::DEFAULT
};

fn capture_and_deliver(trigger: On<UiEmitEvent>, mut delivered: ResMut<DeliveredEmits>) {
    if trigger.event().id != CounterUiState::id() {
        return;
    }
    let frame = rkyv::from_bytes::<CounterFrame, rancor::Error>(trigger.event().payload.as_ref())
        .expect("decode extracted UiStateFrame");
    delivered.0.push((trigger.event().target, frame));
    trigger.event().receipt.mark_delivered();
}

fn count_ui_state_changes(
    states: Query<Ref<UiState<CounterUiState>>>,
    mut observed: ResMut<ObservedWrites>,
) {
    for state in &states {
        if state.is_changed() {
            observed.0 += 1;
        }
    }
}

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        PagePlugin::in_pane(&EXTRACT_PAGE),
        UiStatePlugin::<CounterUiState>::with_post_update_flush(),
        ExtractUiStatePlugin::<HostCounter, CounterUiState>::default(),
    ))
    .init_resource::<DeliveredEmits>()
    .init_resource::<ObservedWrites>()
    .add_observer(capture_and_deliver)
    .add_systems(PostUpdate, count_ui_state_changes.after(ExtractUiStateSet));
    app
}

fn spawn_counter_page(app: &mut App, count: i32, label: &str) -> Entity {
    app.world_mut()
        .spawn((
            PageMetadata {
                url: "app://extract-counter/".into(),
                title: "Extract Counter".into(),
                ..Default::default()
            },
            UiIpcGeneration(1),
            UiIpcNavigationRevision(1),
            UiIpcEpoch(1),
            UiIpcReady,
            HostCounter {
                count,
                label: label.to_string(),
                host_only_revision: 0,
            },
        ))
        .id()
}

#[test]
fn initial_spawn_extracts_and_publishes_ui_state_snapshot() {
    let mut app = build_app();
    let page = spawn_counter_page(&mut app, 7, "initial");

    app.update();

    let delivered = &app.world().resource::<DeliveredEmits>().0;
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].0, page);
    assert_eq!(
        delivered[0].1,
        UiStateFrame::Snapshot(CounterUiState {
            count: 7,
            label: "initial".into(),
        })
    );
}

#[test]
fn mutating_source_component_re_extracts_and_publishes_update() {
    let mut app = build_app();
    let page = spawn_counter_page(&mut app, 1, "start");
    app.update();
    app.world_mut().resource_mut::<DeliveredEmits>().0.clear();

    if let Some(mut source) = app.world_mut().get_mut::<HostCounter>(page) {
        source.count = 42;
        source.label = "updated".into();
    }
    app.update();

    let delivered = &app.world().resource::<DeliveredEmits>().0;
    assert_eq!(delivered.len(), 1);
    assert_eq!(delivered[0].0, page);
    let UiStateFrame::Updates(updates) = &delivered[0].1 else {
        panic!("expected delta updates frame");
    };
    assert_eq!(
        <CounterUiState as vmux_api::UiState>::from_updates(
            Some(CounterUiState {
                count: 1,
                label: "start".into(),
            }),
            updates.clone(),
        ),
        CounterUiState {
            count: 42,
            label: "updated".into(),
        }
    );
}

#[test]
fn unchanged_ticks_skip_extraction_and_perform_zero_redundant_writes() {
    let mut app = build_app();
    let page = spawn_counter_page(&mut app, 3, "steady");
    app.update();
    assert_eq!(app.world().resource::<DeliveredEmits>().0.len(), 1);

    app.world_mut().resource_mut::<DeliveredEmits>().0.clear();
    app.world_mut().resource_mut::<ObservedWrites>().0 = 0;

    app.update();
    app.update();
    app.update();

    assert!(app.world().resource::<DeliveredEmits>().0.is_empty());
    assert_eq!(app.world().resource::<ObservedWrites>().0, 0);

    if let Some(mut source) = app.world_mut().get_mut::<HostCounter>(page) {
        source.host_only_revision += 1;
    }
    app.update();

    assert!(app.world().resource::<DeliveredEmits>().0.is_empty());
    assert_eq!(app.world().resource::<ObservedWrites>().0, 0);
}

#[test]
fn multiple_entities_extract_independently_from_host_ecs_source_of_truth() {
    let mut app = build_app();
    let first = spawn_counter_page(&mut app, 10, "alpha");
    let second = spawn_counter_page(&mut app, 20, "beta");

    app.update();

    let initial = &app.world().resource::<DeliveredEmits>().0;
    assert_eq!(initial.len(), 2);
    assert!(initial.contains(&(
        first,
        UiStateFrame::Snapshot(CounterUiState {
            count: 10,
            label: "alpha".into(),
        })
    )));
    assert!(initial.contains(&(
        second,
        UiStateFrame::Snapshot(CounterUiState {
            count: 20,
            label: "beta".into(),
        })
    )));

    app.world_mut().resource_mut::<DeliveredEmits>().0.clear();
    if let Some(mut source) = app.world_mut().get_mut::<HostCounter>(first) {
        source.count = 11;
    }
    app.update();

    let second_tick = &app.world().resource::<DeliveredEmits>().0;
    assert_eq!(second_tick.len(), 1);
    assert_eq!(second_tick[0].0, first);
    let UiStateFrame::Updates(updates) = &second_tick[0].1 else {
        panic!("expected delta updates frame");
    };
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].count, Some(11));
    assert_eq!(updates[0].label, None);
    assert_eq!(
        <CounterUiState as vmux_api::UiState>::from_updates(
            Some(CounterUiState {
                count: 10,
                label: "alpha".into(),
            }),
            updates.clone(),
        ),
        CounterUiState {
            count: 11,
            label: "alpha".into(),
        }
    );
    assert_eq!(
        app.world().get::<HostCounter>(second),
        Some(&HostCounter {
            count: 20,
            label: "beta".into(),
            host_only_revision: 0,
        })
    );
}
