use std::fmt::Write;
use std::time::Duration;

use bevy::prelude::*;
use vmux_ecs::browser::{BrowserEvaluateRequest, BrowserEvaluateResponse};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, TimePlugin};
use vmux_layout::Browser;

use crate::page_backend::{PageAutomationSet, PageEvalCompleted, PageEvalDispatch};
use crate::scroll::SensitivePageGuard;
use crate::snapshot::BrowserTarget;

struct PageEvalTimeoutDeadline;

const EVAL_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct PageEvalPlugin;

impl Plugin for PageEvalPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<PageEvalTimeoutDeadline>::default())
            .add_message::<BrowserEvaluateRequest>()
            .add_message::<BrowserEvaluateResponse>()
            .add_observer(on_timeout)
            .add_systems(PostUpdate, start.in_set(PageAutomationSet::Prepare))
            .add_systems(
                PostUpdate,
                (observe, cancel_missing)
                    .chain()
                    .in_set(PageAutomationSet::Complete),
            );
    }
}

#[derive(Component)]
struct PageEvalOperation {
    request_id: PageEvalRequestId,
    webview: Entity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PageEvalRequestId([u8; 16]);

impl PageEvalRequestId {
    const PREFIX: &'static str = "eval-";

    fn encode(self) -> String {
        let mut out = String::with_capacity(Self::PREFIX.len() + 32);
        out.push_str(Self::PREFIX);
        for byte in self.0 {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    fn decode(value: &str) -> Option<Self> {
        let hex = value.strip_prefix(Self::PREFIX)?;
        if hex.len() != 32 || !hex.is_ascii() {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = u8::from_str_radix(hex.get(index * 2..index * 2 + 2)?, 16).ok()?;
        }
        Some(Self(bytes))
    }
}

fn start(
    mut reader: MessageReader<BrowserEvaluateRequest>,
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
    clock: Option<Res<Clock>>,
    mut dispatch: MessageWriter<PageEvalDispatch>,
    mut writer: MessageWriter<BrowserEvaluateResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            writer.write(BrowserEvaluateResponse {
                request_id: request.request_id,
                result: Err("browser_evaluate: target page is unavailable".to_string()),
            });
            continue;
        };
        if sensitive.is_read_only(webview) {
            writer.write(BrowserEvaluateResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_evaluate: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let eval_id = PageEvalRequestId(request.request_id);
        let mut spawned = commands.spawn(PageEvalOperation {
            request_id: eval_id,
            webview,
        });
        if let Some(clock) = clock.as_deref() {
            spawned.insert(Deadline::<PageEvalTimeoutDeadline>::after(
                clock,
                EVAL_TIMEOUT,
            ));
        }
        dispatch.write(PageEvalDispatch {
            request_id: eval_id.encode(),
            webview,
            expression: request.expression.clone(),
        });
    }
}

fn observe(
    mut reader: MessageReader<PageEvalCompleted>,
    operations: Query<(Entity, &PageEvalOperation)>,
    mut writer: MessageWriter<BrowserEvaluateResponse>,
    mut commands: Commands,
) {
    for completed in reader.read() {
        let Some(request_id) = PageEvalRequestId::decode(&completed.request_id) else {
            continue;
        };
        let Some((entity, _)) = operations
            .iter()
            .find(|(_, item)| item.request_id == request_id && item.webview == completed.webview)
        else {
            continue;
        };
        let result = match &completed.result {
            Ok(json) => Ok(json.clone()),
            Err(error) if error == "no page backend available" => {
                Err("browser_evaluate: no browser page backend available".to_string())
            }
            Err(error) => Err(error.clone()),
        };
        writer.write(BrowserEvaluateResponse {
            request_id: request_id.0,
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn on_timeout(
    trigger: On<DeadlineReached<PageEvalTimeoutDeadline>>,
    operations: Query<&PageEvalOperation>,
    mut writer: MessageWriter<BrowserEvaluateResponse>,
    mut commands: Commands,
) {
    let Ok(operation) = operations.get(trigger.entity) else {
        return;
    };
    writer.write(BrowserEvaluateResponse {
        request_id: operation.request_id.0,
        result: Err("browser_evaluate timed out".to_string()),
    });
    commands.entity(trigger.entity).despawn();
}

fn cancel_missing(
    operations: Query<(Entity, &PageEvalOperation)>,
    browsers: Query<(), With<Browser>>,
    mut writer: MessageWriter<BrowserEvaluateResponse>,
    mut commands: Commands,
) {
    for (entity, operation) in &operations {
        if browsers.contains(operation.webview) {
            continue;
        }
        writer.write(BrowserEvaluateResponse {
            request_id: operation.request_id.0,
            result: Err("browser page closed before evaluate completed".to_string()),
        });
        commands.entity(entity).despawn();
    }
}
