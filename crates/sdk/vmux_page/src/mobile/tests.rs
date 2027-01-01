use std::future::Future;
use std::pin::pin;
use std::task::{Context, Waker};

use crate::{HostedPage, Page};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Add, Commands, Component, EntityEvent, On, Query, With};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiIpcReady, UiStateWriter};
use vmux_test::TestCorePlugins;
use vmux_ui::hooks::{send as send_ui_event, use_ui_state};
use vmux_ui::transport::HostBinding;

use super::{MobileConfig, MobilePagePlugin, MobileRuntime};

#[vmux_api::ui_state(Default, Eq)]
struct SharedCounterState {
    count: i32,
}

#[vmux_api::ui_event(Eq)]
struct SharedCounterDelta {
    delta: i32,
}

#[derive(Component, Default)]
struct CounterValue(i32);

struct SharedCounterPlugin;

impl Plugin for SharedCounterPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(attach_counter).add_observer(apply_delta);
    }
}

fn attach_counter(
    trigger: On<Add<UiIpcReady>>,
    pages: Query<(), With<HostedPage>>,
    mut writer: UiStateWriter<SharedCounterState>,
    mut commands: Commands,
) {
    let page = trigger.event_target();
    if !pages.contains(page) {
        return;
    }
    commands.entity(page).try_insert(CounterValue(7));
    writer.push(page, SharedCounterState { count: 7 });
}

fn apply_delta(
    trigger: On<UiEvent<SharedCounterDelta>>,
    mut counters: Query<&mut CounterValue>,
    mut writer: UiStateWriter<SharedCounterState>,
) {
    let page = trigger.event().page;
    let Ok(mut value) = counters.get_mut(page) else {
        return;
    };
    value.0 += trigger.event().delta;
    writer.push(page, SharedCounterState { count: value.0 });
}

#[component]
fn SharedCounterView() -> Element {
    let binding = use_ui_state::<SharedCounterState>();
    let count = binding.state.read().count;
    rsx! {
        div { "count:{count}" }
    }
}

static SHARED_COUNTER_PAGE: Page = Page {
    url: "app://counter/",
    component: SharedCounterView,
    title: "Counter",
    permissions: crate::ContractBinding::<SharedCounterState, SharedCounterDelta>::PERMISSIONS,
    contract: crate::ContractBinding::<SharedCounterState, SharedCounterDelta>::INSTALL,
    ..Page::DEFAULT
};

fn flush_dom(dom: &mut VirtualDom) {
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..8 {
        let _ = pin!(dom.wait_for_work()).poll(&mut cx);
        let _ = dom.render_immediate_to_vec();
    }
}

#[test]
fn mobile_host_shares_desktop_page_and_round_trips_ui_state_and_events() {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        MobilePagePlugin::from(MobileConfig {
            title: "Shared Counter".into(),
            startup_page: Some(&SHARED_COUNTER_PAGE),
            stylesheet: Some("body { margin: 0; }".into()),
            headless: true,
            ..Default::default()
        }),
        SharedCounterPlugin,
    ));

    let runtime = MobileRuntime::from(app);

    let mut dom = VirtualDom::new(SharedCounterView);
    dom.provide_root_context(HostBinding::from(runtime));
    dom.rebuild_in_place();
    flush_dom(&mut dom);
    assert!(
        dioxus_ssr::render(&dom).contains("count:7"),
        "initial shared desktop component renders non-default ECS snapshot via PageReady replay"
    );

    dom.runtime()
        .in_scope(ScopeId::ROOT, || {
            send_ui_event(&SharedCounterDelta { delta: 3 })
        })
        .unwrap();
    flush_dom(&mut dom);
    assert!(
        dioxus_ssr::render(&dom).contains("count:10"),
        "shared UI event mutates canonical ECS and updates mounted component"
    );

    dom.runtime()
        .in_scope(ScopeId::ROOT, || {
            send_ui_event(&SharedCounterDelta { delta: -4 })
        })
        .unwrap();
    flush_dom(&mut dom);
    assert!(dioxus_ssr::render(&dom).contains("count:6"));
}

#[test]
fn mobile_host_headless_runner_exits_cleanly() {
    let exit = App::new()
        .add_plugins((
            TestCorePlugins,
            MobilePagePlugin::from(MobileConfig {
                title: "Headless Mobile".into(),
                startup_page: Some(&SHARED_COUNTER_PAGE),
                headless: true,
                ..Default::default()
            }),
            SharedCounterPlugin,
        ))
        .run();
    assert!(exit.is_success());
}
