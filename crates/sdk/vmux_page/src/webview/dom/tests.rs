use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::task::Waker;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use dioxus::prelude::*;
use dioxus_core::ElementId;
use dioxus_html::{EventData, HtmlEvent, SerializedMouseData};
use rkyv::rancor;
use vmux_api::BinEvent;
use vmux_api::address::{PageAddress, PageAddressPublish};
use vmux_ui::hooks::{DeferredSend, EventListenerError, use_ui_state};
use vmux_ui::transport::HostBinding;
use wry::http::{HeaderMap, Request};

use super::{
    DeferredEvent, DeferredEvents, DeliveredFrame, DocumentStarted, Dom, DomDelivered,
    DomInstanceUpdated, DomInteractionEpoch, DomRemounted, EventAdmission, FRAME_APPLIED,
    FRAME_CAPABILITY, FRAME_EPOCH, FRAME_FAILED, FramePoll, FramePollAccepted,
    FramePollAcknowledged, NAVIGATION_REVISION, NextBatch, NextFrame, RestartedRendering,
    SurfaceBridge, SurfaceHost, TakenDeferredEvents,
};
use crate::webview::dom_request::{DomRequest, RequestQueue, TakenDomRequests};
use crate::webview::event_selection::EventSelection;
use crate::webview::frame::InitialFrame;
use crate::webview::measurement::PendingReads;
use crate::{
    AssetResponse, Assets, Embedding, EventRequest, Instance, LifecycleSink, LifecycleUpdate,
    Outbox,
};

fn noop_outbox() -> Outbox {
    Outbox {
        send: Rc::new(|_, _, _, _| Ok(())),
        on_page: None,
        on_title: None,
        on_favicon: None,
        on_console: None,
    }
}

fn unused_assets() -> Assets {
    Assets(Rc::new(|_, reply| {
        let _ = AssetResponse::from((reply, "unused"));
    }))
}

fn recording_lifecycle(updates: Rc<RefCell<Vec<LifecycleUpdate>>>) -> LifecycleSink {
    LifecycleSink(Rc::new(move |update| updates.borrow_mut().push(update)))
}

fn ready_lifecycle(ready: Rc<Cell<bool>>) -> LifecycleSink {
    LifecycleSink(Rc::new(move |update| {
        if matches!(update, LifecycleUpdate::Ready(_)) {
            ready.set(true);
        }
    }))
}

#[component]
fn First() -> Element {
    rsx! { div { "first page" } }
}

#[component]
fn Second() -> Element {
    rsx! { div { "second page" } }
}

fn test_runtime() -> vmux_ecs::AsyncRuntime {
    static TEST_RUNTIME: OnceLock<vmux_ecs::AsyncRuntime> = OnceLock::new();
    TEST_RUNTIME
        .get_or_init(vmux_ecs::AsyncRuntime::new)
        .clone()
}

fn mount_dom(
    component: crate::PageComponent,
    instance: Instance,
    embed: &Embedding,
    blocked: Rc<Cell<bool>>,
) -> Dom {
    Dom::from((component, instance, embed, blocked, test_runtime()))
}

fn embedding() -> Embedding {
    Embedding {
        outbox: noop_outbox(),
        assets: unused_assets(),
        waker: Waker::noop().clone(),
        lifecycle: LifecycleSink::default(),
        navigation_revision: Rc::new(Cell::new(1)),
        ipc_epoch: Rc::new(Cell::new(1)),
    }
}

struct SentEvent {
    id: String,
    bytes: Vec<u8>,
    revision: u64,
    epoch: u64,
}

fn recording_outbox() -> (Outbox, Rc<RefCell<Vec<SentEvent>>>) {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let sent_clone = sent.clone();
    let outbox = Outbox {
        send: Rc::new(move |id, bytes, revision, epoch| {
            sent_clone.borrow_mut().push(SentEvent {
                id: id.to_string(),
                bytes: bytes.to_vec(),
                revision,
                epoch,
            });
            Ok(())
        }),
        on_page: None,
        on_title: None,
        on_favicon: None,
        on_console: None,
    };
    (outbox, sent)
}

#[component]
fn Subscribing() -> Element {
    let revision = HostBinding::current().unwrap().navigation_revision();
    use_effect(use_reactive!(|revision| {
        let _ = revision;
        DeferredSend::new(&PageAddressPublish {
            address: PageAddress::default(),
        })
        .send()
        .unwrap();
    }));
    rsx! { div { "usable initial layout" } }
}

#[test]
fn initial_subscriptions_reissue_after_navigation_and_preserve_the_input_gate() {
    let (outbox, recorded) = recording_outbox();
    let mut embed = embedding();
    embed.outbox = outbox;
    let blocked = Rc::new(Cell::new(true));
    let dom = mount_dom(Subscribing, Instance::default(), &embed, blocked.clone());
    assert!(NextBatch::from(&dom).0.is_some());
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    let _ = NextBatch::from(&dom);
    assert!(recorded.borrow().is_empty());
    assert_eq!(
        HostBinding::from(SurfaceBridge(dom.host.clone()))
            .0
            .send("mutation@1", &[]),
        Err(EventListenerError::Unsupported)
    );
    let _ = DomInstanceUpdated::from((&dom, Instance::default()));
    let _ = NextBatch::from(&dom);
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    let _ = NextBatch::from(&dom);
    blocked.set(false);
    dom.ipc_epoch.set(2);
    let _ = DomInteractionEpoch::from((&dom, 1));
    let sent = recorded.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].id, PageAddressPublish::id());
    rkyv::from_bytes::<PageAddressPublish, rancor::Error>(&sent[0].bytes).unwrap();
    assert_eq!((sent[0].revision, sent[0].epoch), (2, 2));
}

fn event_headers(event: HtmlEvent, revision: u64) -> HeaderMap {
    let encoded = STANDARD.encode(serde_json::to_vec(&event).expect("an event serializes"));
    let mut headers = HeaderMap::new();
    headers.insert("dioxus-data", encoded.parse().unwrap());
    headers.insert("x-vmux-navigation", revision.to_string().parse().unwrap());
    headers.insert("x-vmux-ipc-epoch", "1".parse().unwrap());
    headers
}

fn click_event() -> HtmlEvent {
    HtmlEvent {
        element: ElementId(1),
        name: "click".to_string(),
        bubbles: true,
        data: EventData::Mouse(SerializedMouseData::default()),
    }
}

fn frame_poll(dom: &Dom, revision: u64, header: &str, sequence: u64) -> FramePoll {
    let request = Request::builder()
        .header(NAVIGATION_REVISION, revision.to_string())
        .header(FRAME_EPOCH, dom.ipc_epoch.get().to_string())
        .header(FRAME_CAPABILITY, dom.frame_capability.to_string())
        .header(header, sequence.to_string())
        .body(Vec::new())
        .unwrap();

    FramePoll::try_from(&request).unwrap()
}

fn initial_poll(frame: &InitialFrame) -> FramePoll {
    let script = frame.script();
    let json = script
        .strip_prefix("globalThis.__vmuxInitialFrame=")
        .unwrap()
        .strip_suffix(';')
        .unwrap();
    let packet: serde_json::Value = serde_json::from_str(json).unwrap();
    let request = Request::builder()
        .header(NAVIGATION_REVISION, packet["revision"].as_str().unwrap())
        .header(FRAME_EPOCH, packet["epoch"].as_str().unwrap())
        .header(FRAME_CAPABILITY, packet["capability"].as_str().unwrap())
        .header(FRAME_APPLIED, packet["sequence"].as_str().unwrap())
        .body(Vec::new())
        .unwrap();
    FramePoll::try_from(&request).unwrap()
}

#[test]
fn the_document_carries_an_initial_frame_that_the_next_poll_can_acknowledge() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    dom.ipc_epoch.set(7);
    let frame = InitialFrame::from(&dom);
    let acknowledgement = initial_poll(&frame);

    assert!(FramePollAccepted::from((&acknowledgement, &dom)).0);
    assert!(FramePollAcknowledged::from((&acknowledgement, &dom)).0);
    assert!(NextFrame::from(&dom).0.is_none());
}

#[test]
fn a_reloaded_document_rejects_the_previous_initial_frame_acknowledgement() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let old = initial_poll(&InitialFrame::from(&dom));
    let current = initial_poll(&InitialFrame::from(&dom));

    assert!(!FramePollAccepted::from((&old, &dom)).0);
    assert!(!FramePollAcknowledged::from((&old, &dom)).0);
    assert!(FramePollAccepted::from((&current, &dom)).0);
    assert!(FramePollAcknowledged::from((&current, &dom)).0);
}

#[test]
fn remount_replaces_the_document_without_replacing_the_surface() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let first_render = NextBatch::from(&dom).0.unwrap();
    assert!(String::from_utf8_lossy(&first_render).contains("first page"));
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }

    let _ = DomRemounted::from((&dom, Second as crate::PageComponent, Instance::default()));

    let second_frame = NextFrame::from(&dom).0.unwrap();
    assert!(matches!(
        second_frame.requests[0].request(),
        DomRequest::Remount
    ));
    let second_render = Vec::<u8>::from(second_frame);
    assert!(String::from_utf8_lossy(&second_render).contains("second page"));
    assert!(!String::from_utf8_lossy(&second_render).contains("first page"));
}

#[test]
fn remount_rejects_events_from_the_previous_navigation() {
    let blocked = Rc::new(Cell::new(false));
    let dom = mount_dom(First, Instance::default(), &embedding(), blocked.clone());
    let current = event_headers(click_event(), 1);
    assert!(matches!(
        EventAdmission::from((&dom, &current)),
        EventAdmission::Accepted(_)
    ));

    blocked.set(true);
    assert!(matches!(
        EventAdmission::from((&dom, &current)),
        EventAdmission::Refused
    ));
    blocked.set(false);

    let _ = DomRemounted::from((&dom, Second as crate::PageComponent, Instance::default()));

    assert!(matches!(
        EventAdmission::from((&dom, &current)),
        EventAdmission::Refused
    ));
    assert!(matches!(
        EventAdmission::from((&dom, &event_headers(click_event(), 2))),
        EventAdmission::Accepted(_)
    ));
}

#[test]
fn blocked_lifecycle_event_waits_for_interaction_restore() {
    let blocked = Rc::new(Cell::new(true));
    let dom = mount_dom(First, Instance::default(), &embedding(), blocked);
    let mounted = event_headers(
        HtmlEvent {
            element: ElementId(1),
            name: "mounted".to_string(),
            bubbles: false,
            data: EventData::Mounted,
        },
        1,
    );

    assert!(matches!(
        EventAdmission::from((&dom, &mounted)),
        EventAdmission::Deferred(_)
    ));
}

#[test]
fn deferred_events_are_coalesced_bounded_and_identity_scoped() {
    let event = HtmlEvent {
        element: ElementId(1),
        name: "mounted".to_string(),
        bubbles: false,
        data: EventData::Mounted,
    };
    let encoded = STANDARD.encode(serde_json::to_vec(&event).unwrap());
    let mut coalesced = DeferredEvents::default();
    coalesced.extend([DeferredEvent {
        revision: 1,
        epoch: 1,
        event: EventRequest::try_from(encoded.as_str()).unwrap(),
        selection: EventSelection::default(),
    }]);
    coalesced.extend([DeferredEvent {
        revision: 2,
        epoch: 2,
        event: EventRequest::try_from(encoded.as_str()).unwrap(),
        selection: EventSelection::default(),
    }]);

    assert_eq!(coalesced.events.len(), 1);
    assert!(
        TakenDeferredEvents::from((&mut coalesced, 1, 1))
            .0
            .is_empty()
    );

    let mut bounded = DeferredEvents::default();
    for index in 0..=DeferredEvents::LIMIT {
        let event = HtmlEvent {
            element: ElementId(index),
            name: "mounted".to_string(),
            bubbles: false,
            data: EventData::Mounted,
        };
        let encoded = STANDARD.encode(serde_json::to_vec(&event).unwrap());
        bounded.extend([DeferredEvent {
            revision: 1,
            epoch: 1,
            event: EventRequest::try_from(encoded.as_str()).unwrap(),
            selection: EventSelection::default(),
        }]);
    }

    assert_eq!(bounded.events.len(), DeferredEvents::LIMIT);
}

#[test]
fn interaction_epoch_change_preserves_state_listeners_after_an_unacknowledged_frame() {
    let blocked = Rc::new(Cell::new(true));
    let dom = mount_dom(First, Instance::default(), &embedding(), blocked.clone());
    let _ = NextBatch::from(&dom).0.unwrap();
    let delivered = Rc::new(Cell::new(0));
    let observed = delivered.clone();
    HostBinding::from(SurfaceBridge(dom.host.clone()))
        .0
        .listen(
            "state@1",
            Box::new(move |_| {
                observed.set(observed.get() + 1);
                true
            }),
        )
        .unwrap();
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 1,
        revision: 1,
        failures: 0,
        requests: Vec::new(),
    });
    blocked.set(false);
    dom.ipc_epoch.set(2);

    let _ = DomInteractionEpoch::from((&dom, 1));

    assert!(DomDelivered::from((&dom, "state@1", &[][..])).0);
    assert_eq!(delivered.get(), 1);

    let _ = DomRemounted::from((&dom, First as crate::PageComponent, Instance::default()));

    assert!(!DomDelivered::from((&dom, "state@1", &[][..])).0);
    assert_eq!(delivered.get(), 1);
}

#[vmux_api::ui_state(Default)]
struct PaintState {
    text: String,
}

#[component]
fn PopulatedPage() -> Element {
    let state = use_ui_state::<PaintState>().state;
    let state = state.read();
    rsx! { div {
        if state.text.is_empty() { "placeholder" } else { "{state.text}" }
    } }
}

#[test]
fn an_unacknowledged_interaction_change_preserves_displayed_data_without_another_host_snapshot() {
    let blocked = Rc::new(Cell::new(true));
    let dom = mount_dom(
        PopulatedPage,
        Instance::default(),
        &embedding(),
        blocked.clone(),
    );
    let _ = NextBatch::from(&dom).0.unwrap();
    for _ in 0..4 {
        if let Ok(mut page) = dom.page.try_borrow_mut() {
            page.flushed();
        }
        let _ = NextBatch::from(&dom);
    }
    let frame = vmux_api::UiStateFrame::<PaintState, PaintState>::Snapshot(PaintState {
        text: "already rendered data".to_string(),
    });
    let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
    assert!(DomDelivered::from((&dom, PaintState::id(), bytes.as_slice())).0);
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    let populated = NextBatch::from(&dom).0.unwrap();
    assert!(String::from_utf8_lossy(&populated).contains("already rendered data"));
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 2,
        revision: 1,
        failures: 0,
        requests: Vec::new(),
    });
    blocked.set(false);
    dom.ipc_epoch.set(2);
    let _ = DomInteractionEpoch::from((&dom, 1));

    assert!(NextBatch::from(&dom).0.is_none());
    let acknowledged = frame_poll(&dom, 1, FRAME_APPLIED, 2);
    assert!(FramePollAcknowledged::from((&acknowledged, &dom)).0);
    assert!(NextBatch::from(&dom).0.is_none());
    let _ = NextFrame::from(&dom);
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }

    let _ = DomRemounted::from((
        &dom,
        PopulatedPage as crate::PageComponent,
        Instance::default(),
    ));
    let replacement = NextBatch::from(&dom).0.unwrap();
    let replacement = String::from_utf8_lossy(&replacement);
    assert!(replacement.contains("placeholder"));
    assert!(!replacement.contains("already rendered data"));
}

#[test]
fn first_document_load_keeps_an_unacknowledged_initial_frame() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let _ = NextBatch::from(&dom).0.unwrap();
    assert!(dom.page.borrow().awaiting_flush());

    let _ = DocumentStarted::from(&dom);

    assert_eq!(dom.navigation_revision.get(), 1);
    assert!(TakenDomRequests::from(&dom.requests).0.is_empty());
    assert!(dom.mounted.get());
    assert!(dom.page.borrow().awaiting_flush());
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    assert!(NextBatch::from(&dom).0.is_none());
}

#[test]
fn first_document_load_before_the_initial_poll_keeps_the_initial_render() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );

    let _ = DocumentStarted::from(&dom);

    assert_eq!(dom.navigation_revision.get(), 1);
    assert!(TakenDomRequests::from(&dom.requests).0.is_empty());
    let initial = NextBatch::from(&dom).0.unwrap();
    assert!(String::from_utf8_lossy(&initial).contains("first page"));
}

#[test]
fn document_reload_rebuilds_the_current_page() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let _ = NextBatch::from(&dom).0.unwrap();
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    let _ = DocumentStarted::from(&dom);

    let _ = DocumentStarted::from(&dom);

    assert_eq!(dom.navigation_revision.get(), 2);
    let rebuilt = NextBatch::from(&dom).0.unwrap();
    assert!(String::from_utf8_lossy(&rebuilt).contains("first page"));
}

#[test]
fn malformed_event_is_refused_while_the_surface_is_blocked() {
    let blocked = Rc::new(Cell::new(true));
    let dom = mount_dom(First, Instance::default(), &embedding(), blocked);
    let mut headers = HeaderMap::new();
    headers.insert("x-vmux-navigation", "1".parse().unwrap());
    headers.insert("x-vmux-ipc-epoch", "1".parse().unwrap());

    assert!(matches!(
        EventAdmission::from((&dom, &headers)),
        EventAdmission::Refused
    ));
}

#[test]
fn frame_acknowledgement_identifies_the_revision_that_was_applied() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    dom.navigation_revision.set(7);
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 9,
        revision: 7,
        failures: 0,
        requests: Vec::new(),
    });
    let request = frame_poll(&dom, 7, FRAME_APPLIED, 9);
    let stale = frame_poll(&dom, 7, FRAME_APPLIED, 8);

    assert!(FramePollAccepted::from((&request, &dom)).0);
    assert_eq!(request.acknowledged, Some(9));
    assert_eq!(stale.acknowledged, Some(8));
    assert!(
        !dom.delivered_frame
            .borrow()
            .as_ref()
            .is_some_and(|frame| { frame.sequence == stale.acknowledged.unwrap() })
    );
}

#[test]
fn frame_failure_count_only_applies_to_the_delivered_frame() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    dom.navigation_revision.set(7);
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 9,
        revision: 7,
        failures: 0,
        requests: Vec::new(),
    });
    let failed = frame_poll(&dom, 7, FRAME_FAILED, 9);
    let stale = frame_poll(&dom, 7, FRAME_FAILED, 8);

    assert!(FramePollAccepted::from((&failed, &dom)).0);
    assert_eq!(failed.failed, Some(9));
    assert_eq!(stale.failed, Some(8));
    assert_eq!(dom.delivered_frame.borrow().as_ref().unwrap().failures, 0);
}

#[test]
fn updating_an_instance_requests_ready_for_the_new_navigation() {
    let updates = Rc::new(RefCell::new(Vec::new()));
    let embedding = Embedding {
        outbox: noop_outbox(),
        assets: unused_assets(),
        waker: Waker::noop().clone(),
        lifecycle: recording_lifecycle(updates.clone()),
        navigation_revision: Rc::new(Cell::new(1)),
        ipc_epoch: Rc::new(Cell::new(1)),
    };
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding,
        Rc::new(Cell::new(false)),
    );
    let _ = NextBatch::from(&dom);
    updates.borrow_mut().clear();

    let _ = DomInstanceUpdated::from((&dom, Instance::default()));
    let _ = NextBatch::from(&dom);

    assert_eq!(
        updates.borrow().as_slice(),
        [LifecycleUpdate::Navigated(2), LifecycleUpdate::Ready(2)]
    );
}

#[derive(Clone, Default)]
struct SharedLayout {
    mounts: Rc<Cell<usize>>,
    expanded: Rc<RefCell<Option<Signal<bool>>>>,
    observed: Rc<Cell<bool>>,
}

#[component]
fn StatefulPage() -> Element {
    let layout = use_context::<SharedLayout>();
    let mounted = layout.mounts.clone();
    use_hook(move || mounted.set(mounted.get() + 1));
    let expanded = use_signal(|| false);
    layout.expanded.borrow_mut().replace(expanded);
    layout.observed.set(expanded());
    let route = consume_context::<String>();
    rsx! { aside { "shared layout" } main { "{route}" } span { "{expanded}" } }
}

#[test]
fn navigation_and_focus_preserve_shared_layout_until_the_inflight_frame_is_acknowledged() {
    let layout = SharedLayout::default();
    let initial = layout.clone();
    let dom = mount_dom(
        StatefulPage,
        Instance::from(move |scope: crate::PageScope<'_>| {
            (&scope).extend([initial.clone()]);
            (&scope).extend(["first".to_string()]);
        }),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let _ = NextBatch::from(&dom).0.unwrap();
    layout.expanded.borrow_mut().as_mut().unwrap().set(true);
    if let Ok(mut page) = dom.page.try_borrow_mut() {
        page.flushed();
    }
    let _ = NextBatch::from(&dom).0.unwrap();
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 9,
        revision: 1,
        failures: 0,
        requests: Vec::new(),
    });
    let next = layout.clone();
    let _ = DomInstanceUpdated::from((
        &dom,
        Instance::from(move |scope: crate::PageScope<'_>| {
            (&scope).extend([next.clone()]);
            (&scope).extend(["second".to_string()]);
        }),
    ));
    dom.ipc_epoch.set(2);
    let _ = DomInteractionEpoch::from((&dom, 1));
    assert!(NextBatch::from(&dom).0.is_none());
    assert!(matches!(
        EventAdmission::from((
            &dom,
            &event_headers(
                HtmlEvent {
                    element: ElementId(1),
                    name: "click".to_string(),
                    bubbles: true,
                    data: EventData::Mouse(SerializedMouseData::default()),
                },
                1
            )
        )),
        EventAdmission::Refused
    ));
    let mut acknowledgement = frame_poll(&dom, 2, FRAME_APPLIED, 9);
    acknowledgement.capability += 1;
    assert!(!FramePollAcknowledged::from((&acknowledgement, &dom)).0);
    acknowledgement.capability = dom.frame_capability;
    acknowledgement.acknowledged = Some(8);
    assert!(!FramePollAcknowledged::from((&acknowledgement, &dom)).0);
    acknowledgement.acknowledged = Some(9);
    assert!(FramePollAcknowledged::from((&acknowledgement, &dom)).0);
    let frame = NextFrame::from(&dom).0.unwrap();
    assert!(
        frame
            .requests
            .iter()
            .all(|queued| !matches!(queued.request(), DomRequest::Remount))
    );
    assert!(String::from_utf8_lossy(&Vec::<u8>::from(frame)).contains("second"));
    assert_eq!(layout.mounts.get(), 1);
    assert!(layout.observed.get());
}

#[test]
fn inactive_listener_does_not_leave_a_deliverable_empty_entry() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    HostBinding::from(SurfaceBridge(dom.host.clone()))
        .0
        .listen("state", Box::new(|_| false))
        .unwrap();

    assert!(DomDelivered::from((&dom, "state", &[][..])).0);
    assert!(!dom.host.listeners.borrow().contains_key("state"));
    assert!(!DomDelivered::from((&dom, "state", &[][..])).0);
}

#[test]
fn a_pending_document_rebuild_keeps_its_remount_after_navigation_and_input_identity_change() {
    let dom = mount_dom(
        First,
        Instance::default(),
        &embedding(),
        Rc::new(Cell::new(false)),
    );
    let _ = NextFrame::from(&dom).0.unwrap();
    dom.delivered_frame.borrow_mut().replace(DeliveredFrame {
        sequence: 1,
        revision: 1,
        failures: 0,
        requests: Vec::new(),
    });
    let _ = RestartedRendering::from(&dom);
    dom.ipc_epoch.set(2);
    let _ = DomInteractionEpoch::from((&dom, 1));
    let _ = DomInstanceUpdated::from((&dom, Instance::default()));
    dom.ipc_epoch.set(3);
    let _ = DomInteractionEpoch::from((&dom, 2));
    let body = Vec::<u8>::from(NextFrame::from(&dom).0.unwrap());
    let length = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
    let requests: Vec<serde_json::Value> = serde_json::from_slice(&body[4..4 + length]).unwrap();
    let remounts = requests
        .iter()
        .filter(|request| request["kind"] == "remount")
        .collect::<Vec<_>>();
    assert_eq!(remounts.len(), 1);
    assert_eq!(remounts[0]["epoch"], 3);
    assert_eq!(remounts[0]["revision"], 2);
    assert!(body.len() > 4 + length);
    assert!(!dom.remount_pending.get());
}

#[test]
fn ready_waits_until_the_current_render_has_registered_its_listeners() {
    let ready = Rc::new(Cell::new(false));
    let lifecycle = ready_lifecycle(ready.clone());
    let ready_requested = Rc::new(Cell::new(false));
    let blocked = Rc::new(Cell::new(true));
    let host = HostBinding::from(SurfaceBridge(Rc::new(SurfaceHost {
        outbox: noop_outbox(),
        listeners: Rc::new(RefCell::new(HashMap::new())),
        typed_listeners: Rc::new(RefCell::new(HashMap::new())),
        requests: RequestQueue::default(),
        reads: PendingReads::from(lifecycle.clone()),
        selection: Rc::default(),
        lifecycle,
        navigation_revision: Rc::new(Cell::new(1)),
        ipc_epoch: Rc::new(Cell::new(1)),
        blocked,
        ready_requested: ready_requested.clone(),
        deferred_sends: Rc::default(),
        waker: Waker::noop().clone(),
    })));

    assert!(matches!(
        host.0.send("action@1", &[]),
        Err(EventListenerError::Unsupported)
    ));
    host.0.send(vmux_api::PageReady::id(), &[]).unwrap();

    assert!(!ready.get());
    assert!(ready_requested.get());
}
