use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Waker};

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Add, Commands, Component, EntityEvent, On, Query, With};
use dioxus::prelude::*;
use vmux_api::BinEvent;
use vmux_ecs::{UiEvent, UiIpcReady, UiPlugin, UiStateWriter};
use vmux_page::{HostedPage, Page};
use vmux_ui::hooks::{send as send_ui_event, use_ui_state};
use vmux_ui::transport::HostBinding;

use super::{MobileConfig, MobilePlugin, MobileRuntime};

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
        app.add_plugins(UiPlugin::<SharedCounterState, SharedCounterDelta>::default())
            .add_observer(attach_counter)
            .add_observer(apply_delta);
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

static SHARED_COUNTER_PAGE: Page = Page::pane("app://counter/", SharedCounterView)
    .titled("Counter")
    .with_permissions(&[
        SharedCounterState::PERMISSION,
        SharedCounterDelta::PERMISSION,
    ]);

fn flush_dom(dom: &mut VirtualDom) {
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..8 {
        let _ = std::pin::pin!(dom.wait_for_work()).poll(&mut cx);
        let _ = dom.render_immediate_to_vec();
    }
}

#[test]
fn mobile_host_shares_desktop_page_and_round_trips_ui_state_and_events() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::ShutdownPlugin,
        vmux_ecs::UiIpcPlugin,
        MobilePlugin::new(
            MobileConfig::new("Shared Counter")
                .page(&SHARED_COUNTER_PAGE)
                .stylesheet("body { margin: 0; }")
                .headless(),
        ),
        SharedCounterPlugin,
    ));

    let runtime = Rc::new(MobileRuntime::from_app(app));

    let mut dom = VirtualDom::new(SharedCounterView);
    dom.provide_root_context(HostBinding(runtime.clone()));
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
            vmux_ecs::ShutdownPlugin,
            vmux_ecs::UiIpcPlugin,
            MobilePlugin::new(
                MobileConfig::new("Headless Mobile")
                    .page(&SHARED_COUNTER_PAGE)
                    .headless(),
            ),
            SharedCounterPlugin,
        ))
        .run();
    assert!(exit.is_success());
}
