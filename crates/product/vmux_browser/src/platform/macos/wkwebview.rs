use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::core::prelude::BinIpcNavigationRevision;
use vmux_page::{PageNavigationCommitted, WryWebViews};

use super::native_focus::HostedSurfaceGeneration;
use crate::page_backend::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleRecorded, PageDispatchedEvals,
    PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted, PageEvalDispatch,
    PageNetworkBuffer, PageScriptDispatch, PageSnapshotCompleted, PageSnapshotDispatch,
};
use vmux_webview::NATIVE_DOM_SNAPSHOT_JS;
use vmux_webview::mailbox::{PageConsoleReceiver, PageConsoleUpdate};

struct WkWebViewSnapshotRaw {
    request_id: String,
    webview: Entity,
    doc_revision: PageDocRevision,
    raw_eval: String,
    fallback_url: Option<String>,
    fallback_title: Option<String>,
}

#[derive(Resource)]
struct WkWebViewSnapshotChannel {
    sender: async_channel::Sender<WkWebViewSnapshotRaw>,
    receiver: async_channel::Receiver<WkWebViewSnapshotRaw>,
}

impl Default for WkWebViewSnapshotChannel {
    fn default() -> Self {
        let (sender, receiver) = async_channel::unbounded();
        Self { sender, receiver }
    }
}

impl From<WkWebViewSnapshotRaw> for PageSnapshotCompleted {
    fn from(raw: WkWebViewSnapshotRaw) -> Self {
        let trimmed = raw.raw_eval.trim();
        let unwrapped = if trimmed.starts_with('"')
            && let Ok(unquoted) = serde_json::from_str::<String>(trimmed)
        {
            unquoted
        } else {
            raw.raw_eval
        };
        let normalized =
            match serde_json::from_str::<vmux_webview::dom_snapshot::RawSnapshot>(&unwrapped) {
                Ok(mut snapshot) => {
                    if let Some(url) = raw
                        .fallback_url
                        .as_deref()
                        .filter(|value| !value.trim().is_empty())
                    {
                        snapshot.url = url.to_string();
                    }
                    if let Some(title) = raw
                        .fallback_title
                        .as_deref()
                        .filter(|value| !value.trim().is_empty())
                    {
                        snapshot.title = title.to_string();
                    }
                    Ok(serde_json::to_string(&snapshot).unwrap_or(unwrapped))
                }
                Err(error) => Err(format!("snapshot parse error: {error}")),
            };
        Self {
            request_id: raw.request_id,
            webview: raw.webview,
            doc_revision: raw.doc_revision,
            result: normalized,
        }
    }
}

struct WkWebViewEvalRaw {
    request_id: String,
    webview: Entity,
    raw_eval: String,
}

#[derive(Resource)]
struct WkWebViewEvalChannel {
    sender: async_channel::Sender<WkWebViewEvalRaw>,
    receiver: async_channel::Receiver<WkWebViewEvalRaw>,
}

impl Default for WkWebViewEvalChannel {
    fn default() -> Self {
        let (sender, receiver) = async_channel::unbounded();
        Self { sender, receiver }
    }
}

impl From<WkWebViewEvalRaw> for PageEvalCompleted {
    fn from(raw: WkWebViewEvalRaw) -> Self {
        let trimmed = raw.raw_eval.trim();
        let unwrapped = if trimmed.starts_with('"')
            && let Ok(unquoted) = serde_json::from_str::<String>(trimmed)
        {
            unquoted
        } else {
            raw.raw_eval
        };
        let result = match serde_json::from_str::<serde_json::Value>(&unwrapped) {
            Ok(envelope) if envelope.get("ok").and_then(|v| v.as_bool()) == Some(true) => {
                let value = envelope
                    .get("value")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                Ok(serde_json::to_string(&value).unwrap_or_else(|_| "null".to_string()))
            }
            Ok(envelope) => Err(envelope
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("JavaScript evaluation failed")
                .to_string()),
            Err(error) => Err(format!("browser_evaluate parse error: {error}")),
        };
        Self {
            request_id: raw.request_id,
            webview: raw.webview,
            result,
        }
    }
}

pub(crate) struct WkWebViewPageBackendPlugin;

impl Plugin for WkWebViewPageBackendPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WkWebViewSnapshotChannel>()
            .init_resource::<WkWebViewEvalChannel>()
            .add_systems(
                PostUpdate,
                (
                    sync_revisions.before(PageAutomationSet::Prepare),
                    (dispatch_scripts, dispatch_snapshots, dispatch_evals)
                        .chain()
                        .in_set(PageAutomationSet::Dispatch),
                    (drain_snapshots, drain_evals, drain_console).in_set(PageAutomationSet::Drain),
                ),
            );
    }
}

fn sync_revisions(
    changed: Query<
        (
            Entity,
            &HostedSurfaceGeneration,
            &BinIpcNavigationRevision,
            Option<&PageDocRevision>,
        ),
        Or<(
            Changed<HostedSurfaceGeneration>,
            Changed<BinIpcNavigationRevision>,
        )>,
    >,
    mut consoles: Query<&mut PageConsoleBuffer>,
    mut networks: Query<&mut PageNetworkBuffer>,
    mut commands: Commands,
) {
    for (entity, generation, navigation, current) in &changed {
        let next = PageDocRevision {
            surface_generation: generation.0,
            navigation_revision: navigation.0,
        };
        if current.copied() == Some(next) {
            continue;
        }
        commands
            .entity(entity)
            .try_insert(next)
            .try_remove::<crate::snapshot::LastSnapshotRefs>();
        if let Ok(mut buffer) = consoles.get_mut(entity) {
            buffer.entries.clear();
        }
        if let Ok(mut buffer) = networks.get_mut(entity) {
            buffer.entries.clear();
        }
    }
}

fn dispatch_scripts(
    mut scripts: MessageReader<PageScriptDispatch>,
    views: Option<NonSend<WryWebViews>>,
) {
    let Some(views) = views else {
        return;
    };
    for dispatch in scripts.read() {
        if let Some(surface) = views.active.get(&dispatch.webview) {
            let _ = surface
                .raw
                .evaluate_script(&dispatch.script)
                .inspect_err(|error| error!("vmux_page: script evaluation failed: {error}"));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dispatch_snapshots(
    mut requests: MessageReader<PageSnapshotDispatch>,
    views: Option<NonSend<WryWebViews>>,
    committed: Query<&PageNavigationCommitted>,
    channel: Res<WkWebViewSnapshotChannel>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    metadata_q: Query<(Option<&vmux_ecs::PageMetadata>, Option<&ChildOf>)>,
    stack_meta_q: Query<&vmux_ecs::PageMetadata>,
    mut dispatched: ResMut<PageDispatchedSnapshots>,
) {
    let Some(views) = views else {
        return;
    };
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        if !committed.get(request.webview).is_ok_and(|state| state.0) {
            continue;
        }
        let Some(surface) = views.active.get(&request.webview) else {
            continue;
        };
        let meta = metadata_q
            .get(request.webview)
            .ok()
            .and_then(|(own, parent)| own.or_else(|| stack_meta_q.get(parent?.parent()).ok()));
        let fallback_url = meta.map(|m| m.url.clone());
        let fallback_title = meta.map(|m| m.title.clone());
        let sender = channel.sender.clone();
        let wake = proxy.as_deref().map(|p| (**p).clone());
        let owned_id = request.request_id.clone();
        let webview = request.webview;
        let doc_revision = request.doc_revision;
        let sent = surface
            .raw
            .evaluate_script_with_callback(NATIVE_DOM_SNAPSHOT_JS, move |raw_eval| {
                let _ = sender.try_send(WkWebViewSnapshotRaw {
                    request_id: owned_id.clone(),
                    webview,
                    doc_revision,
                    raw_eval,
                    fallback_url: fallback_url.clone(),
                    fallback_title: fallback_title.clone(),
                });
                if let Some(wake) = &wake {
                    let _ = wake.send_event(WinitUserEvent::WakeUp);
                }
            })
            .inspect_err(|error| error!("vmux_page: script evaluation failed: {error}"))
            .is_ok();
        if sent {
            dispatched.claimed.insert(request.request_id.clone());
        }
    }
}

fn dispatch_evals(
    mut requests: MessageReader<PageEvalDispatch>,
    views: Option<NonSend<WryWebViews>>,
    committed: Query<&PageNavigationCommitted>,
    channel: Res<WkWebViewEvalChannel>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut dispatched: ResMut<PageDispatchedEvals>,
) {
    let Some(views) = views else {
        return;
    };
    for request in requests.read() {
        if dispatched.claimed.contains(&request.request_id) {
            continue;
        }
        if !committed.get(request.webview).is_ok_and(|state| state.0) {
            continue;
        }
        let Some(surface) = views.active.get(&request.webview) else {
            continue;
        };
        let wrapped = format!(
            "(()=>{{try{{let __v=(\n{}\n);if(typeof __v==='function')__v=__v();return JSON.stringify({{ok:true,value:__v===undefined?null:__v}});}}catch(__e){{return JSON.stringify({{ok:false,error:String(__e&&__e.stack||__e)}});}}}})()",
            request.expression
        );
        let sender = channel.sender.clone();
        let wake = proxy.as_deref().map(|p| (**p).clone());
        let owned_id = request.request_id.clone();
        let webview = request.webview;
        let sent = surface
            .raw
            .evaluate_script_with_callback(&wrapped, move |raw_eval| {
                let _ = sender.try_send(WkWebViewEvalRaw {
                    request_id: owned_id.clone(),
                    webview,
                    raw_eval,
                });
                if let Some(wake) = &wake {
                    let _ = wake.send_event(WinitUserEvent::WakeUp);
                }
            })
            .inspect_err(|error| error!("vmux_page: script evaluation failed: {error}"))
            .is_ok();
        if sent {
            dispatched.claimed.insert(request.request_id.clone());
        }
    }
}

fn drain_snapshots(
    channel: Res<WkWebViewSnapshotChannel>,
    mut completed: MessageWriter<PageSnapshotCompleted>,
) {
    while let Ok(raw) = channel.receiver.try_recv() {
        completed.write(PageSnapshotCompleted::from(raw));
    }
}

fn drain_evals(
    channel: Res<WkWebViewEvalChannel>,
    mut completed: MessageWriter<PageEvalCompleted>,
) {
    while let Ok(raw) = channel.receiver.try_recv() {
        completed.write(PageEvalCompleted::from(raw));
    }
}

fn drain_console(
    receivers: Query<&PageConsoleReceiver>,
    mut recorded: MessageWriter<PageConsoleRecorded>,
) {
    let mut updates: Vec<PageConsoleUpdate> = Vec::new();
    for receiver in &receivers {
        receiver.0.drain_into(&mut updates);
        for update in updates.drain(..) {
            recorded.write(PageConsoleRecorded {
                webview: update.webview,
                level: update.level,
                text: update.text,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::process::{Command, Stdio};
    use vmux_webview::dom_snapshot::{RawSnapshot, Snapshot};

    #[test]
    fn converts_json_quoted_wry_eval_and_preserves_canonical_metadata() {
        let inner = serde_json::json!({
            "url": "vmux://start/",
            "title": "Start",
            "nodes": [
                {
                    "tag": "button",
                    "text": "New Session",
                    "value": "",
                    "attrs": [["aria-label", "New Session"]],
                    "bounds": [12, 24, 120, 32]
                }
            ],
            "viewport": {
                "scrollX": 0,
                "scrollY": 0,
                "width": 1280,
                "height": 720,
                "pageWidth": 1280,
                "pageHeight": 720
            }
        })
        .to_string();
        let completed = PageSnapshotCompleted::from(WkWebViewSnapshotRaw {
            request_id: "req-1".into(),
            webview: Entity::PLACEHOLDER,
            doc_revision: PageDocRevision {
                surface_generation: 2,
                navigation_revision: 5,
            },
            raw_eval: serde_json::to_string(&inner).unwrap(),
            fallback_url: Some("vmux://sessions/claude/abc".into()),
            fallback_title: Some("Fix login bug".into()),
        });
        let raw: RawSnapshot = serde_json::from_str(&completed.result.unwrap()).unwrap();
        let snapshot = Snapshot::from(raw);
        assert_eq!(snapshot.url, "vmux://sessions/claude/abc");
        assert_eq!(snapshot.title, "Fix login bug");
        assert_eq!(snapshot.nodes.len(), 1);
        assert_eq!(snapshot.nodes[0].role, "button");
        assert_eq!(snapshot.nodes[0].name, "New Session");
    }

    #[test]
    fn empty_eval_result_produces_explicit_error_not_fake_empty_snapshot() {
        let completed = PageSnapshotCompleted::from(WkWebViewSnapshotRaw {
            request_id: "req-2".into(),
            webview: Entity::PLACEHOLDER,
            doc_revision: PageDocRevision::default(),
            raw_eval: String::new(),
            fallback_url: Some("vmux://projects/".into()),
            fallback_title: Some("Projects".into()),
        });
        assert!(completed.result.is_err());
    }

    #[test]
    fn wkwebview_eval_raw_unwraps_value_and_surfaces_js_error() {
        let ok_inner = serde_json::json!({"ok": true, "value": {"theme": "light"}}).to_string();
        let ok = PageEvalCompleted::from(WkWebViewEvalRaw {
            request_id: "eval-1".into(),
            webview: Entity::PLACEHOLDER,
            raw_eval: serde_json::to_string(&ok_inner).unwrap(),
        });
        assert_eq!(ok.result.unwrap(), r#"{"theme":"light"}"#);

        let err_inner = serde_json::json!({"ok": false, "error": "TypeError: boom"}).to_string();
        let err = PageEvalCompleted::from(WkWebViewEvalRaw {
            request_id: "eval-2".into(),
            webview: Entity::PLACEHOLDER,
            raw_eval: serde_json::to_string(&err_inner).unwrap(),
        });
        assert_eq!(err.result.unwrap_err(), "TypeError: boom");
    }

    #[test]
    fn native_dom_snapshot_script_filters_hidden_redacts_passwords_and_propagates_truncation() {
        let harness = r#"
const fs = require('fs');
const source = fs.readFileSync(0, 'utf8');

function el(tag, opts = {}) {
  const attrs = new Map(Object.entries(opts.attrs || {}));
  const node = {
    tagName: tag.toUpperCase(),
    innerText: opts.text ?? '',
    value: opts.value,
    checked: opts.checked,
    disabled: opts.disabled,
    visibility: opts.visibility ?? 'visible',
    firstElementChild: null,
    nextElementSibling: null,
    hasAttribute: (k) => attrs.has(k),
    getAttribute: (k) => (attrs.has(k) ? attrs.get(k) : null),
    getBoundingClientRect: () => opts.rect || { left: 0, top: 0, width: 0, height: 0 },
  };
  const children = opts.children || [];
  for (let i = 0; i < children.length; i += 1) {
    if (i === 0) node.firstElementChild = children[i];
    if (i + 1 < children.length) children[i].nextElementSibling = children[i + 1];
  }
  return node;
}

globalThis.getComputedStyle = (node) => ({ visibility: node.visibility || 'visible' });
globalThis.window = { innerWidth: 1200, innerHeight: 800, scrollX: 0, scrollY: 40 };
globalThis.location = { href: 'vmux://settings/' };
globalThis.document = {
  URL: 'vmux://settings/',
  title: 'Settings',
  documentElement: { scrollWidth: 1200, scrollHeight: 1600 },
  body: el('body', {
    rect: { left: 0, top: 0, width: 1200, height: 800 },
    children: [
      el('script', { text: 'ignored', rect: { left: 0, top: 0, width: 100, height: 20 } }),
      el('div', {
        visibility: 'hidden',
        rect: { left: 0, top: 0, width: 400, height: 200 },
        children: [
          el('button', {
            text: 'HiddenBtn',
            visibility: 'hidden',
            rect: { left: 10, top: 10, width: 80, height: 28 },
          }),
          el('button', {
            text: 'RestoredBtn',
            visibility: 'visible',
            rect: { left: 10, top: 50, width: 90, height: 28 },
          }),
        ],
      }),
      el('div', {
        rect: { left: 0, top: 0, width: 0, height: 0 },
        children: [
          el('h1', { text: 'Workspace Settings', rect: { left: 20, top: 16, width: 300, height: 32 } }),
          el('input', {
            value: 'super-secret',
            attrs: { type: 'password', placeholder: 'API token' },
            rect: { left: 20, top: 112, width: 240, height: 32 },
          }),
        ],
      }),
    ],
  }),
};

const result = (0, eval)(source);
process.stdout.write(JSON.stringify(result));
"#;

        let mut child = Command::new("node")
            .args(["-e", harness])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("node is required for native_dom_snapshot.js test");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(NATIVE_DOM_SNAPSHOT_JS.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let raw_eval = String::from_utf8(output.stdout).unwrap();
        let completed = PageSnapshotCompleted::from(WkWebViewSnapshotRaw {
            request_id: "req-3".into(),
            webview: Entity::PLACEHOLDER,
            doc_revision: PageDocRevision::default(),
            raw_eval,
            fallback_url: Some("vmux://settings/".into()),
            fallback_title: None,
        });
        let raw: RawSnapshot = serde_json::from_str(&completed.result.unwrap()).unwrap();
        let snapshot = Snapshot::from(raw);

        assert_eq!(snapshot.nodes.len(), 3);
        assert_eq!(snapshot.nodes[0].name, "RestoredBtn");
        assert_eq!(snapshot.nodes[1].name, "Workspace Settings");
        assert_eq!(snapshot.nodes[2].name, "API token");
        assert_eq!(snapshot.nodes[2].value, None);
        assert!(!snapshot.truncated);
    }
}
