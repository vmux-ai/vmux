#![cfg(feature = "webview")]

use bevy_app::{App, PostUpdate};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_page::webview::{
    ClickScript, ClippedDragRegion, CookieConsentUrl, DragPointQuery, HostedPageLifecycle,
    KeyChordScript, NATIVE_DOM_SNAPSHOT_JS, PageAutomationSet, PageConsoleBuffer,
    PageConsoleRecorded, PageDispatchedEvals, PageDispatchedSnapshots, PageDocRevision,
    PageEvalCompleted, PageEvalDispatch, PageNetworkBuffer, PageNetworkRecorded,
    PageSnapshotCompleted, PageSnapshotDispatch, PublishedWindowDragRegions, RawDomNode,
    RawSnapshot, ScrollScript, Snapshot, WebviewPlugin, WindowDragRegion, WindowedFrameRect,
    WindowedPageFrames, WindowedPagePointQuery,
};

#[test]
fn standalone_webview_plugin_rejects_unclaimed_snapshots_and_evals() {
    let mut app = App::new();
    app.add_plugins(WebviewPlugin);
    let webview = app.world_mut().spawn(PageDocRevision::default()).id();

    app.world_mut().write_message(PageSnapshotDispatch {
        request_id: "snap-1".to_string(),
        webview,
        doc_revision: PageDocRevision {
            surface_generation: 1,
            navigation_revision: 2,
        },
    });
    app.world_mut().write_message(PageEvalDispatch {
        request_id: "eval-1".to_string(),
        webview,
        expression: "1 + 1".to_string(),
    });

    app.update();

    let snapshots: Vec<_> = app
        .world()
        .resource::<Messages<PageSnapshotCompleted>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].request_id, "snap-1");
    assert!(snapshots[0].result.is_err());

    let evals: Vec<_> = app
        .world()
        .resource::<Messages<PageEvalCompleted>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(evals.len(), 1);
    assert_eq!(evals[0].request_id, "eval-1");
    assert!(evals[0].result.is_err());
}

#[test]
fn standalone_webview_plugin_honors_backend_claims_and_records_console_and_network() {
    let mut app = App::new();
    app.add_plugins(WebviewPlugin).add_systems(
        PostUpdate,
        claim_requests.in_set(PageAutomationSet::Dispatch),
    );
    let webview = app.world_mut().spawn_empty().id();

    app.world_mut().write_message(PageSnapshotDispatch {
        request_id: "snap-claimed".to_string(),
        webview,
        doc_revision: PageDocRevision::default(),
    });
    app.world_mut().write_message(PageEvalDispatch {
        request_id: "eval-claimed".to_string(),
        webview,
        expression: "document.title".to_string(),
    });
    app.world_mut().write_message(PageConsoleRecorded {
        webview,
        level: "warn".to_string(),
        text: "slow query".to_string(),
    });
    app.world_mut().write_message(PageNetworkRecorded {
        webview,
        url: "https://example.com/api".to_string(),
        method: "GET".to_string(),
        resource_type: "fetch".to_string(),
        status: 200,
        status_text: "OK".to_string(),
        bytes: 128,
        failed: false,
    });

    app.update();

    assert_eq!(
        app.world()
            .resource::<Messages<PageSnapshotCompleted>>()
            .iter_current_update_messages()
            .count(),
        0
    );
    assert_eq!(
        app.world()
            .resource::<Messages<PageEvalCompleted>>()
            .iter_current_update_messages()
            .count(),
        0
    );
    let console = app
        .world()
        .get::<PageConsoleBuffer>(webview)
        .expect("console buffer inserted");
    assert_eq!(console.entries.len(), 1);
    assert_eq!(console.entries[0].level, "warn");
    assert_eq!(console.entries[0].text, "slow query");

    let network = app
        .world()
        .get::<PageNetworkBuffer>(webview)
        .expect("network buffer inserted");
    assert_eq!(network.entries.len(), 1);
    assert_eq!(network.entries[0].status, 200);
    assert_eq!(network.entries[0].url, "https://example.com/api");
}

#[test]
fn standalone_webview_plugin_initializes_frames_drag_regions_and_pure_helpers() {
    let mut app = App::new();
    app.add_plugins(WebviewPlugin);

    let frames = app
        .world_mut()
        .query::<&WindowedPageFrames>()
        .single(app.world())
        .expect("single WindowedPageFrames")
        .clone();
    frames.0.0.send_replace(vec![WindowedFrameRect {
        left: 10.0,
        top: 20.0,
        width: 300.0,
        height: 200.0,
    }]);
    assert!(bool::from(WindowedPagePointQuery(&frames.0, 100.0, 100.0)));
    assert_eq!(
        Option::<WindowedFrameRect>::from(&frames.0),
        Some(WindowedFrameRect {
            left: 10.0,
            top: 20.0,
            width: 300.0,
            height: 200.0,
        })
    );

    let window = app.world_mut().spawn_empty().id();
    let region = Option::<WindowDragRegion>::from(ClippedDragRegion {
        left: 0.0,
        top: 0.0,
        width: 200.0,
        height: 36.0,
        bounds_min: Vec2::ZERO,
        bounds_max: Vec2::new(400.0, 40.0),
        scale: 1.0,
    })
    .expect("drag region");
    app.world_mut()
        .query::<&mut PublishedWindowDragRegions>()
        .single_mut(app.world_mut())
        .expect("single PublishedWindowDragRegions")
        .allowed
        .push((window, region));
    let published = app
        .world_mut()
        .query::<&PublishedWindowDragRegions>()
        .single(app.world())
        .expect("single PublishedWindowDragRegions")
        .clone();
    assert!(bool::from(DragPointQuery(&published, window, 50.0, 18.0)));

    let snapshot = Snapshot::from(RawSnapshot {
        url: "https://example.com".to_string(),
        title: "Example".to_string(),
        nodes: vec![RawDomNode {
            tag: "button".to_string(),
            text: "Submit".to_string(),
            value: String::new(),
            attrs: Vec::new(),
            bounds: [10, 20, 80, 30],
        }],
        viewport: None,
        truncated: false,
    });
    assert_eq!(snapshot.nodes.len(), 1);
    assert!(NATIVE_DOM_SNAPSHOT_JS.contains("SNAPSHOT_ATTRS"));
    assert!(String::from(ClickScript([10, 20, 80, 30])).contains("elementFromPoint(50,35)"));
    assert!(
        String::from(ScrollScript {
            to: Some("bottom"),
            delta: None,
            anchor: None,
        })
        .contains("scrollHeight")
    );
    assert!(
        String::from(KeyChordScript {
            chord: "Cmd+K",
            anchor: None,
        })
        .contains("metaKey:true")
    );
    assert!(bool::from(CookieConsentUrl("https://example.com")));
    let lifecycle = HostedPageLifecycle {
        navigation_revision: 3,
        frame_revision_painted: 3,
        ..Default::default()
    };
    assert!(
        lifecycle.navigation_revision > 2
            && lifecycle.frame_revision_painted >= lifecycle.navigation_revision
    );
}

fn claim_requests(
    mut snapshots: MessageReader<PageSnapshotDispatch>,
    mut evals: MessageReader<PageEvalDispatch>,
    mut claimed_snapshots: Single<&mut PageDispatchedSnapshots>,
    mut claimed_evals: Single<&mut PageDispatchedEvals>,
) {
    for request in snapshots.read() {
        claimed_snapshots.claimed.insert(request.request_id.clone());
    }
    for request in evals.read() {
        claimed_evals.claimed.insert(request.request_id.clone());
    }
}
