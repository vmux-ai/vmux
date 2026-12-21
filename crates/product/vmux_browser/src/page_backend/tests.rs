use bevy::ecs::message::Messages;
use bevy::prelude::*;
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserConsoleMessagesRequest, BrowserConsoleMessagesResponse,
    BrowserEvaluateRequest, BrowserEvaluateResponse, BrowserFillRequest, BrowserHoverRequest,
    BrowserInteractResponse, BrowserNetworkRequestsRequest, BrowserNetworkRequestsResponse,
    BrowserPressKeyRequest, BrowserScrollRequest, BrowserScrollResponse, BrowserSelectRequest,
    BrowserSnapshotRequest, BrowserSnapshotResponse, BrowserWaitForRequest, BrowserWaitForResponse,
};
use vmux_layout::Browser;
use vmux_layout::pane::Pane;
use vmux_layout::stack::Stack;

use super::{
    PageAutomationSet, PageConsoleRecorded, PageDispatchedEvals, PageDispatchedSnapshots,
    PageDocRevision, PageEvalCompleted, PageEvalDispatch, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch,
};
use crate::page_console::PageConsolePlugin;
use crate::page_eval::PageEvalPlugin;
use crate::page_network::PageNetworkPlugin;
use crate::page_wait::PageWaitPlugin;
use crate::scroll::{ScrollPlugin, SensitivePaneMask};
use crate::snapshot::{LastSnapshotRefs, SnapshotPlugin};

#[derive(Resource, Default)]
struct FakePageBackend {
    scripts: Vec<(Entity, String)>,
    next_snapshots: Vec<String>,
    fallback_snapshot: String,
    evals: Vec<(Entity, String)>,
    next_eval_results: Vec<Option<Result<String, String>>>,
}

struct FakePageBackendPlugin;

impl Plugin for FakePageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<FakePageBackend>()
            .init_resource::<PageDispatchedSnapshots>()
            .init_resource::<PageDispatchedEvals>()
            .add_message::<PageSnapshotDispatch>()
            .add_message::<PageSnapshotCompleted>()
            .add_message::<PageScriptDispatch>()
            .add_message::<PageConsoleRecorded>()
            .add_message::<PageNetworkRecorded>()
            .add_message::<PageEvalDispatch>()
            .add_message::<PageEvalCompleted>()
            .configure_sets(
                PostUpdate,
                (
                    PageAutomationSet::Prepare,
                    PageAutomationSet::Dispatch,
                    PageAutomationSet::RejectUnclaimed,
                    PageAutomationSet::Drain,
                    PageAutomationSet::Complete,
                )
                    .chain()
                    .in_set(crate::BrowserSystemSet::Snapshot)
                    .after(crate::BrowserSystemSet::Scroll),
            )
            .add_systems(
                PostUpdate,
                (
                    fake_clear_claimed.before(PageAutomationSet::Dispatch),
                    (
                        fake_dispatch_scripts,
                        fake_dispatch_snapshots,
                        fake_dispatch_evals,
                    )
                        .chain()
                        .in_set(PageAutomationSet::Dispatch),
                ),
            );
    }
}

fn fake_clear_claimed(
    mut dispatched: ResMut<PageDispatchedSnapshots>,
    mut evals: ResMut<PageDispatchedEvals>,
) {
    dispatched.claimed.clear();
    evals.claimed.clear();
}

fn fake_dispatch_evals(
    mut requests: MessageReader<PageEvalDispatch>,
    mut dispatched: ResMut<PageDispatchedEvals>,
    mut fake: ResMut<FakePageBackend>,
    mut completed: MessageWriter<PageEvalCompleted>,
) {
    for request in requests.read() {
        dispatched.claimed.insert(request.request_id.clone());
        fake.evals
            .push((request.webview, request.expression.clone()));
        if let Some(outcome) = if !fake.next_eval_results.is_empty() {
            fake.next_eval_results.remove(0)
        } else {
            Some(Ok("null".to_string()))
        } {
            completed.write(PageEvalCompleted {
                request_id: request.request_id.clone(),
                webview: request.webview,
                result: outcome,
            });
        }
    }
}

fn fake_dispatch_scripts(
    mut scripts: MessageReader<PageScriptDispatch>,
    mut fake: ResMut<FakePageBackend>,
) {
    for dispatch in scripts.read() {
        fake.scripts
            .push((dispatch.webview, dispatch.script.clone()));
    }
}

fn fake_dispatch_snapshots(
    mut requests: MessageReader<PageSnapshotDispatch>,
    mut dispatched: ResMut<PageDispatchedSnapshots>,
    mut fake: ResMut<FakePageBackend>,
    mut completed: MessageWriter<PageSnapshotCompleted>,
) {
    for request in requests.read() {
        dispatched.claimed.insert(request.request_id.clone());
        let json = if !fake.next_snapshots.is_empty() {
            fake.next_snapshots.remove(0)
        } else {
            fake.fallback_snapshot.clone()
        };
        completed.write(PageSnapshotCompleted {
            request_id: request.request_id.clone(),
            webview: request.webview,
            doc_revision: request.doc_revision,
            result: Ok(json),
        });
    }
}

fn sample_raw_snapshot(label: &str) -> String {
    serde_json::json!({
        "url": "vmux://settings/",
        "title": "Settings",
        "nodes": [
            {
                "tag": "button",
                "text": label,
                "value": "",
                "attrs": [["aria-label", label]],
                "bounds": [20, 30, 120, 32]
            },
            {
                "tag": "select",
                "text": "",
                "value": "light",
                "attrs": [["aria-label", "Theme"]],
                "bounds": [20, 80, 160, 32]
            }
        ],
        "viewport": {
            "scrollX": 0,
            "scrollY": 0,
            "width": 1280,
            "height": 720,
            "pageWidth": 1280,
            "pageHeight": 1440
        }
    })
    .to_string()
}

fn automation_app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        FakePageBackendPlugin,
        SnapshotPlugin,
        ScrollPlugin,
        PageWaitPlugin,
        PageConsolePlugin,
        PageNetworkPlugin,
        PageEvalPlugin,
    ))
    .add_message::<crate::WebviewLoadCompleted>()
    .add_message::<vmux_ecs::service::ServiceRequest>()
    .insert_resource(vmux_ecs::time::Clock::fake(0));

    let pane = app.world_mut().spawn(Pane).id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::bundle(),
            vmux_ecs::LastActivatedAt::now(),
            ChildOf(pane),
        ))
        .id();
    let metadata = vmux_ecs::PageMetadata {
        url: "vmux://settings/".to_string(),
        title: "Settings".to_string(),
        ..default()
    };
    let webview = app
        .world_mut()
        .spawn((
            Browser,
            metadata.clone(),
            PageDocRevision {
                surface_generation: 1,
                navigation_revision: 1,
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(webview),
            metadata,
        ));
    app.world_mut()
        .resource_mut::<FakePageBackend>()
        .fallback_snapshot = sample_raw_snapshot("Save");
    (app, webview)
}

#[test]
fn swappable_backend_drives_snapshot_interact_and_rejects_stale_refs() {
    let (mut app, webview) = automation_app();

    app.world_mut()
        .resource_mut::<Messages<BrowserSnapshotRequest>>()
        .write(BrowserSnapshotRequest {
            request_id: [1; 16],
            pane: None,
            webview: None,
        });
    app.update();

    let snaps = app
        .world_mut()
        .resource_mut::<Messages<BrowserSnapshotResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(snaps.len(), 1);
    assert!(snaps[0].result.as_ref().unwrap().contains("Save"));
    assert_eq!(
        app.world()
            .get::<LastSnapshotRefs>(webview)
            .unwrap()
            .doc_revision,
        PageDocRevision {
            surface_generation: 1,
            navigation_revision: 1,
        }
    );

    app.world_mut()
        .resource_mut::<Messages<BrowserHoverRequest>>()
        .write(BrowserHoverRequest {
            request_id: [2; 16],
            pane: None,
            reference: 0,
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserSelectRequest>>()
        .write(BrowserSelectRequest {
            request_id: [3; 16],
            pane: None,
            reference: 1,
            value: "dark".to_string(),
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserPressKeyRequest>>()
        .write(BrowserPressKeyRequest {
            request_id: [4; 16],
            pane: None,
            key: "Meta+k".to_string(),
            reference: Some(0),
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserScrollRequest>>()
        .write(BrowserScrollRequest {
            request_id: [5; 16],
            pane: None,
            to: None,
            delta: Some(300),
            reference: Some(0),
        });
    app.update();

    let scripts = &app.world().resource::<FakePageBackend>().scripts;
    assert_eq!(scripts.len(), 4);
    assert!(scripts.iter().any(|(_, s)| s.contains("mouseover")));
    assert!(scripts.iter().any(|(_, s)| s.contains("HTMLSelectElement")));
    assert!(scripts.iter().any(|(_, s)| s.contains("metaKey:true")));
    assert!(scripts.iter().any(|(_, s)| s.contains("scrollTop+=300")));

    let interact_responses = app
        .world_mut()
        .resource_mut::<Messages<BrowserInteractResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(interact_responses.len(), 3);
    assert!(interact_responses.iter().all(|r| r.result.is_ok()));

    let scroll_responses = app
        .world_mut()
        .resource_mut::<Messages<BrowserScrollResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(scroll_responses.len(), 1);
    assert!(scroll_responses[0].result.is_ok());

    app.world_mut().entity_mut(webview).insert(PageDocRevision {
        surface_generation: 1,
        navigation_revision: 2,
    });
    app.world_mut()
        .resource_mut::<Messages<BrowserClickRequest>>()
        .write(BrowserClickRequest {
            request_id: [6; 16],
            pane: None,
            reference: 0,
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserFillRequest>>()
        .write(BrowserFillRequest {
            request_id: [7; 16],
            pane: None,
            reference: 0,
            value: "new".to_string(),
            submit: false,
        });
    app.update();

    let stale = app
        .world_mut()
        .resource_mut::<Messages<BrowserInteractResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(stale.len(), 2);
    assert!(stale.iter().all(|r| {
        r.result
            .as_ref()
            .is_err_and(|msg| msg.contains("stale after navigation"))
    }));
}

#[test]
fn browser_wait_for_polls_until_text_appears() {
    let (mut app, _) = automation_app();
    app.world_mut()
        .resource_mut::<FakePageBackend>()
        .next_snapshots = vec![
        sample_raw_snapshot("Loading"),
        sample_raw_snapshot("ReadyNow"),
    ];

    app.world_mut()
        .resource_mut::<Messages<BrowserWaitForRequest>>()
        .write(BrowserWaitForRequest {
            request_id: [8; 16],
            pane: None,
            text: Some("readynow".to_string()),
            timeout_ms: 5_000,
        });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<BrowserWaitForResponse>>()
            .drain()
            .next()
            .is_none()
    );

    vmux_ecs::time::ClockOps(app.world().resource::<vmux_ecs::time::Clock>())
        .advance(std::time::Duration::from_millis(200));
    app.update();
    let results = app
        .world_mut()
        .resource_mut::<Messages<BrowserWaitForResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 1);
    assert!(results[0].result.as_ref().unwrap().contains("ReadyNow"));
}

#[test]
fn browser_wait_for_times_out_when_text_never_appears() {
    let (mut app, _) = automation_app();
    app.world_mut()
        .resource_mut::<Messages<BrowserWaitForRequest>>()
        .write(BrowserWaitForRequest {
            request_id: [11; 16],
            pane: None,
            text: Some("NeverHere".to_string()),
            timeout_ms: 500,
        });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<BrowserWaitForResponse>>()
            .drain()
            .next()
            .is_none()
    );

    vmux_ecs::time::ClockOps(app.world().resource::<vmux_ecs::time::Clock>())
        .advance(std::time::Duration::from_millis(600));
    app.update();
    let results = app
        .world_mut()
        .resource_mut::<Messages<BrowserWaitForResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 1);
    assert!(
        results[0]
            .result
            .as_ref()
            .is_err_and(|msg| msg.contains("timed out waiting for \"NeverHere\""))
    );
}

#[test]
fn browser_console_messages_filters_by_level_and_clears() {
    let (mut app, webview) = automation_app();
    app.world_mut()
        .resource_mut::<Messages<PageConsoleRecorded>>()
        .write(PageConsoleRecorded {
            webview,
            level: "info".to_string(),
            text: "booted".to_string(),
        });
    app.world_mut()
        .resource_mut::<Messages<PageConsoleRecorded>>()
        .write(PageConsoleRecorded {
            webview,
            level: "error".to_string(),
            text: "boom".to_string(),
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserConsoleMessagesRequest>>()
        .write(BrowserConsoleMessagesRequest {
            request_id: [9; 16],
            pane: None,
            level: Some("error".to_string()),
            clear: true,
        });
    app.update();

    let results = app
        .world_mut()
        .resource_mut::<Messages<BrowserConsoleMessagesResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 1);
    let parsed: serde_json::Value =
        serde_json::from_str(results[0].result.as_ref().unwrap()).unwrap();
    assert_eq!(parsed["url"], "vmux://settings/");
    assert_eq!(parsed["messages"].as_array().unwrap().len(), 1);
    assert_eq!(parsed["messages"][0]["text"], "boom");

    app.world_mut()
        .resource_mut::<Messages<BrowserConsoleMessagesRequest>>()
        .write(BrowserConsoleMessagesRequest {
            request_id: [10; 16],
            pane: None,
            level: None,
            clear: false,
        });
    app.update();

    let after_clear = app
        .world_mut()
        .resource_mut::<Messages<BrowserConsoleMessagesResponse>>()
        .drain()
        .collect::<Vec<_>>();
    let parsed: serde_json::Value =
        serde_json::from_str(after_clear[0].result.as_ref().unwrap()).unwrap();
    assert!(parsed["messages"].as_array().unwrap().is_empty());
}

#[test]
fn browser_network_requests_filters_by_kind_and_failed_only_and_clears() {
    let (mut app, webview) = automation_app();
    app.world_mut()
        .resource_mut::<Messages<PageNetworkRecorded>>()
        .write(PageNetworkRecorded {
            webview,
            url: "https://api.example.com/ok".into(),
            method: "GET".into(),
            resource_type: "xhr".into(),
            status: 200,
            status_text: "OK".into(),
            bytes: 128,
            failed: false,
        });
    app.world_mut()
        .resource_mut::<Messages<PageNetworkRecorded>>()
        .write(PageNetworkRecorded {
            webview,
            url: "https://api.example.com/fail".into(),
            method: "POST".into(),
            resource_type: "xhr".into(),
            status: 500,
            status_text: "Internal Server Error".into(),
            bytes: 42,
            failed: true,
        });
    app.world_mut()
        .resource_mut::<Messages<PageNetworkRecorded>>()
        .write(PageNetworkRecorded {
            webview,
            url: "https://cdn.example.com/missing.png".into(),
            method: "GET".into(),
            resource_type: "image".into(),
            status: 404,
            status_text: "Not Found".into(),
            bytes: 0,
            failed: true,
        });
    app.world_mut()
        .resource_mut::<Messages<BrowserNetworkRequestsRequest>>()
        .write(BrowserNetworkRequestsRequest {
            request_id: [12; 16],
            pane: None,
            resource_type: Some("xhr".into()),
            failed_only: true,
            clear: true,
        });
    app.update();

    let responses = app
        .world_mut()
        .resource_mut::<Messages<BrowserNetworkRequestsResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(responses.len(), 1);
    let parsed: serde_json::Value =
        serde_json::from_str(responses[0].result.as_ref().unwrap()).unwrap();
    let list = parsed["requests"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["url"], "https://api.example.com/fail");
    assert_eq!(list[0]["status"], 500);

    app.world_mut()
        .resource_mut::<Messages<BrowserNetworkRequestsRequest>>()
        .write(BrowserNetworkRequestsRequest {
            request_id: [13; 16],
            pane: None,
            resource_type: None,
            failed_only: false,
            clear: false,
        });
    app.update();
    let cleared = app
        .world_mut()
        .resource_mut::<Messages<BrowserNetworkRequestsResponse>>()
        .drain()
        .collect::<Vec<_>>();
    let parsed: serde_json::Value =
        serde_json::from_str(cleared[0].result.as_ref().unwrap()).unwrap();
    assert!(parsed["requests"].as_array().unwrap().is_empty());
}

#[test]
fn browser_evaluate_returns_result_blocks_sensitive_pages_and_times_out() {
    let (mut app, webview) = automation_app();
    app.world_mut()
        .resource_mut::<FakePageBackend>()
        .next_eval_results = vec![Some(Ok(r#""Settings""#.into())), None];

    app.world_mut()
        .resource_mut::<Messages<BrowserEvaluateRequest>>()
        .write(BrowserEvaluateRequest {
            request_id: [14; 16],
            pane: None,
            expression: "document.title".into(),
        });
    app.update();
    let ok = app
        .world_mut()
        .resource_mut::<Messages<BrowserEvaluateResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].result.as_deref().unwrap(), r#""Settings""#);

    app.world_mut()
        .resource_mut::<Messages<BrowserEvaluateRequest>>()
        .write(BrowserEvaluateRequest {
            request_id: [15; 16],
            pane: None,
            expression: "new Promise(() => {})".into(),
        });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<BrowserEvaluateResponse>>()
            .drain()
            .next()
            .is_none()
    );
    vmux_ecs::time::ClockOps(app.world().resource::<vmux_ecs::time::Clock>())
        .advance(std::time::Duration::from_secs(11));
    app.update();
    let timed_out = app
        .world_mut()
        .resource_mut::<Messages<BrowserEvaluateResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(timed_out.len(), 1);
    assert!(
        timed_out[0]
            .result
            .as_ref()
            .is_err_and(|msg| msg.contains("timed out"))
    );

    app.world_mut()
        .entity_mut(webview)
        .insert(SensitivePaneMask);
    app.world_mut()
        .resource_mut::<Messages<BrowserEvaluateRequest>>()
        .write(BrowserEvaluateRequest {
            request_id: [16; 16],
            pane: None,
            expression: "document.cookie".into(),
        });
    app.update();
    let blocked = app
        .world_mut()
        .resource_mut::<Messages<BrowserEvaluateResponse>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(blocked.len(), 1);
    assert!(
        blocked[0]
            .result
            .as_ref()
            .is_err_and(|msg| msg.contains("sensitive/banking"))
    );
}
