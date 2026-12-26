use bevy::prelude::*;
use bevy_cef::core::prelude::WebviewCommittedNavigationEvent;
use bevy_cef::prelude::{
    Browsers, CefConsoleReceiver, CefEvalResultEvent, CefEvalResultReceiver, CefNetworkReceiver,
    SnapshotResult,
};

use crate::page_backend::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleRecorded, PageDispatchedEvals,
    PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted, PageEvalDispatch,
    PageNetworkBuffer, PageNetworkRecorded, PageScriptDispatch, PageSnapshotCompleted,
    PageSnapshotDispatch,
};

#[derive(Component)]
struct CefPendingSnapshot {
    request_id: String,
    webview: Entity,
    doc_revision: PageDocRevision,
}

#[derive(Component)]
struct CefPendingEval {
    webview: Entity,
    message_id: i32,
    request_id: String,
}

struct CefEvalRaw(String, CefEvalResultEvent);

impl From<CefEvalRaw> for PageEvalCompleted {
    fn from(CefEvalRaw(request_id, raw): CefEvalRaw) -> Self {
        if !raw.success {
            let error = serde_json::from_str::<serde_json::Value>(&raw.result_json)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .and_then(|m| m.as_str())
                        .map(str::to_string)
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if raw.result_json.trim().is_empty() {
                        "browser_evaluate: DevTools Runtime.evaluate failed".to_string()
                    } else {
                        raw.result_json
                    }
                });
            return Self {
                request_id,
                webview: raw.webview,
                result: Err(error),
            };
        }
        let parsed: serde_json::Value = match serde_json::from_str(&raw.result_json) {
            Ok(value) => value,
            Err(error) => {
                return Self {
                    request_id,
                    webview: raw.webview,
                    result: Err(format!("browser_evaluate parse error: {error}")),
                };
            }
        };
        if let Some(details) = parsed.get("exceptionDetails") {
            let message = details
                .pointer("/exception/description")
                .and_then(|v| v.as_str())
                .or_else(|| details.get("text").and_then(|v| v.as_str()))
                .unwrap_or("JavaScript exception")
                .to_string();
            return Self {
                request_id,
                webview: raw.webview,
                result: Err(message),
            };
        }
        let value = match parsed.get("result") {
            Some(result) => {
                if let Some(val) = result.get("value") {
                    val.clone()
                } else if let Some(unserializable) = result.get("unserializableValue") {
                    unserializable.clone()
                } else if result.get("type").and_then(|v| v.as_str()) == Some("undefined") {
                    serde_json::Value::Null
                } else if let Some(desc) = result.get("description") {
                    desc.clone()
                } else {
                    serde_json::Value::Null
                }
            }
            None => serde_json::Value::Null,
        };
        let encoded = serde_json::to_string(&value).unwrap_or_else(|_| "null".to_string());
        Self {
            request_id,
            webview: raw.webview,
            result: Ok(encoded),
        }
    }
}

pub(super) struct CefPageBackendPlugin;

impl Plugin for CefPageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                sync_revisions.before(PageAutomationSet::Prepare),
                (dispatch_scripts, dispatch_snapshots, dispatch_evals)
                    .chain()
                    .in_set(PageAutomationSet::Dispatch),
                (drain_snapshots, drain_evals, drain_console, drain_network)
                    .in_set(PageAutomationSet::Drain),
            ),
        );
    }
}

fn sync_revisions(
    mut committed: MessageReader<WebviewCommittedNavigationEvent>,
    mut revisions: Query<&mut PageDocRevision>,
    mut consoles: Query<&mut PageConsoleBuffer>,
    mut networks: Query<&mut PageNetworkBuffer>,
    mut commands: Commands,
) {
    for event in committed.read() {
        if !event.is_main_frame {
            continue;
        }
        if let Ok(mut revision) = revisions.get_mut(event.webview) {
            revision.navigation_revision = revision.navigation_revision.wrapping_add(1).max(1);
        } else {
            commands.entity(event.webview).try_insert(PageDocRevision {
                surface_generation: 0,
                navigation_revision: 1,
            });
        }
        commands
            .entity(event.webview)
            .try_remove::<crate::snapshot::LastSnapshotRefs>();
        if let Ok(mut buffer) = consoles.get_mut(event.webview) {
            buffer.entries.clear();
        }
        if let Ok(mut buffer) = networks.get_mut(event.webview) {
            buffer.entries.clear();
        }
    }
}

fn dispatch_scripts(
    mut scripts: MessageReader<PageScriptDispatch>,
    cef_browsers: Option<NonSend<Browsers>>,
) {
    let Some(cef_browsers) = cef_browsers else {
        return;
    };
    for dispatch in scripts.read() {
        if cef_browsers.has_browser(dispatch.webview) {
            cef_browsers.execute_js(&dispatch.webview, &dispatch.script);
        }
    }
}

fn dispatch_snapshots(
    mut requests: MessageReader<PageSnapshotDispatch>,
    cef_browsers: Option<NonSend<Browsers>>,
    mut dispatched: Single<&mut PageDispatchedSnapshots>,
    mut commands: Commands,
) {
    let Some(cef_browsers) = cef_browsers else {
        return;
    };
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        if cef_browsers.request_snapshot(&request.webview, &request.request_id) {
            dispatched.claimed.insert(request.request_id.clone());
            commands.spawn((
                ChildOf(request.webview),
                CefPendingSnapshot {
                    request_id: request.request_id.clone(),
                    webview: request.webview,
                    doc_revision: request.doc_revision,
                },
            ));
        }
    }
}

fn dispatch_evals(
    mut requests: MessageReader<PageEvalDispatch>,
    cef_browsers: Option<NonSend<Browsers>>,
    mut dispatched: Single<&mut PageDispatchedEvals>,
    mut commands: Commands,
) {
    let Some(cef_browsers) = cef_browsers else {
        return;
    };
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        let wrapped = format!(
            "(async()=>{{const __v=(\n{}\n);return typeof __v==='function'?await __v():await __v;}})()",
            request.expression
        );
        if let Some(message_id) = cef_browsers.evaluate_js_with_result(&request.webview, &wrapped) {
            dispatched.claimed.insert(request.request_id.clone());
            commands.spawn((
                ChildOf(request.webview),
                CefPendingEval {
                    webview: request.webview,
                    message_id,
                    request_id: request.request_id.clone(),
                },
            ));
        }
    }
}

fn drain_snapshots(
    mut results: MessageReader<SnapshotResult>,
    pending: Query<(Entity, &CefPendingSnapshot)>,
    mut completed: MessageWriter<PageSnapshotCompleted>,
    mut commands: Commands,
) {
    for result in results.read() {
        let mut doc_revision = PageDocRevision::default();
        if let Some((entity, item)) = pending
            .iter()
            .find(|(_, item)| item.request_id == result.request_id)
        {
            if item.webview == result.webview {
                doc_revision = item.doc_revision;
            }
            commands.entity(entity).try_despawn();
        }
        completed.write(PageSnapshotCompleted {
            request_id: result.request_id.clone(),
            webview: result.webview,
            doc_revision,
            result: Ok(result.json.clone()),
        });
    }
}

fn drain_evals(
    receiver: Option<Res<CefEvalResultReceiver>>,
    pending: Query<(Entity, &CefPendingEval)>,
    mut completed: MessageWriter<PageEvalCompleted>,
    mut commands: Commands,
) {
    let Some(receiver) = receiver else {
        return;
    };
    while let Ok(event) = receiver.0.try_recv() {
        let Some((entity, item)) = pending
            .iter()
            .find(|(_, item)| item.webview == event.webview && item.message_id == event.message_id)
        else {
            continue;
        };
        let request_id = item.request_id.clone();
        commands.entity(entity).try_despawn();
        completed.write(PageEvalCompleted::from(CefEvalRaw(request_id, event)));
    }
}

fn drain_console(
    receiver: Option<Res<CefConsoleReceiver>>,
    mut recorded: MessageWriter<PageConsoleRecorded>,
) {
    let Some(receiver) = receiver else {
        return;
    };
    while let Ok(event) = receiver.0.try_recv() {
        recorded.write(PageConsoleRecorded {
            webview: event.webview,
            level: event.level,
            text: event.text,
        });
    }
}

fn drain_network(
    receiver: Option<Res<CefNetworkReceiver>>,
    mut recorded: MessageWriter<PageNetworkRecorded>,
) {
    let Some(receiver) = receiver else {
        return;
    };
    while let Ok(event) = receiver.0.try_recv() {
        recorded.write(PageNetworkRecorded {
            webview: event.webview,
            url: event.url,
            method: event.method,
            resource_type: event.resource_type,
            status: event.status,
            status_text: event.status_text,
            bytes: event.bytes,
            failed: event.failed,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cef_eval_raw_extracts_value_and_exception_details() {
        let ok = PageEvalCompleted::from(CefEvalRaw(
            "eval-1".into(),
            CefEvalResultEvent {
                webview: Entity::PLACEHOLDER,
                message_id: 1,
                success: true,
                result_json: r#"{"result":{"type":"object","value":{"count":3,"ok":true}}}"#.into(),
            },
        ));
        assert_eq!(ok.result.unwrap(), r#"{"count":3,"ok":true}"#);

        let undef = PageEvalCompleted::from(CefEvalRaw(
            "eval-2".into(),
            CefEvalResultEvent {
                webview: Entity::PLACEHOLDER,
                message_id: 2,
                success: true,
                result_json: r#"{"result":{"type":"undefined"}}"#.into(),
            },
        ));
        assert_eq!(undef.result.unwrap(), "null");

        let exc = PageEvalCompleted::from(CefEvalRaw(
            "eval-3".into(),
            CefEvalResultEvent {
                webview: Entity::PLACEHOLDER,
                message_id: 3,
                success: true,
                result_json: r#"{"exceptionDetails":{"text":"Uncaught","exception":{"description":"ReferenceError: nope is not defined"}}}"#.into(),
            },
        ));
        assert!(
            exc.result
                .unwrap_err()
                .contains("ReferenceError: nope is not defined")
        );
    }
}
