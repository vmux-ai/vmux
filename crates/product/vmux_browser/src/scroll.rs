use bevy::ecs::system::Commands;
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserInteractResponse, BrowserScrollRequest,
    BrowserSnapshotRequest,
};

use crate::snapshot::{BrowserTarget, LastSnapshotRefs};

pub(crate) struct ScrollPlugin;

#[derive(Component)]
pub(crate) struct ScrollSnapshotResponseRoute {
    pub request_id: [u8; 16],
}

#[derive(Component)]
pub(crate) struct InteractSnapshotResponseRoute {
    pub request_id: [u8; 16],
}

impl Plugin for ScrollPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<BrowserScrollRequest>()
            .add_message::<BrowserClickRequest>()
            .add_message::<BrowserFillRequest>()
            .add_systems(
                Update,
                (run_scrolls, run_clicks, run_fills)
                    .in_set(crate::BrowserSystemSet::Scroll)
                    .after(crate::BrowserSystemSet::DrivePendingNavigationSnapshots)
                    .after(vmux_command::WriteCommandRequests),
            );
    }
}

fn run_scrolls(
    mut reader: MessageReader<BrowserScrollRequest>,
    cef_browsers: NonSend<Browsers>,
    targets: BrowserTarget,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let webview = targets.resolve(None, request.pane.as_deref());
        if let Some(webview) = webview {
            let js = match (request.to.as_deref(), request.delta) {
                (Some("top"), _) => "window.scrollTo(0,0)".to_string(),
                (Some("bottom"), _) => {
                    "window.scrollTo(0,document.documentElement.scrollHeight)".to_string()
                }
                (_, Some(delta)) => format!("window.scrollBy(0,{delta})"),
                _ => "void 0".to_string(),
            };
            cef_browsers.execute_js(&webview, &js);
        }
        commands.spawn(ScrollSnapshotResponseRoute {
            request_id: request.request_id,
        });
        snap_writer.write(BrowserSnapshotRequest {
            request_id: request.request_id,
            pane: request.pane.clone(),
            webview,
        });
    }
}

fn run_clicks(
    mut reader: MessageReader<BrowserClickRequest>,
    cef_browsers: NonSend<Browsers>,
    targets: BrowserTarget,
    refs_q: Query<&LastSnapshotRefs>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_click: target page is unavailable".to_string()),
            });
            continue;
        };
        let Some(bbox) = refs_q
            .get(webview)
            .ok()
            .and_then(|refs| refs.0.get(&request.reference).copied())
        else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_click: unknown ref {} — call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        };
        let js = InteractionScript::click_js(bbox);
        cef_browsers.execute_js(&webview, &js);
        commands.spawn(InteractSnapshotResponseRoute {
            request_id: request.request_id,
        });
        snap_writer.write(BrowserSnapshotRequest {
            request_id: request.request_id,
            pane: request.pane.clone(),
            webview: Some(webview),
        });
    }
}

fn run_fills(
    mut reader: MessageReader<BrowserFillRequest>,
    cef_browsers: NonSend<Browsers>,
    targets: BrowserTarget,
    refs_q: Query<&LastSnapshotRefs>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_fill: target page is unavailable".to_string()),
            });
            continue;
        };
        let Some(bbox) = refs_q
            .get(webview)
            .ok()
            .and_then(|refs| refs.0.get(&request.reference).copied())
        else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_fill: unknown ref {} — call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        };
        let js = InteractionScript::fill_js(bbox, &request.value, request.submit);
        cef_browsers.execute_js(&webview, &js);
        commands.spawn(InteractSnapshotResponseRoute {
            request_id: request.request_id,
        });
        snap_writer.write(BrowserSnapshotRequest {
            request_id: request.request_id,
            pane: request.pane.clone(),
            webview: Some(webview),
        });
    }
}

struct InteractionScript([i32; 4]);

impl InteractionScript {
    fn click_js(bbox: [i32; 4]) -> String {
        let (cx, cy) = Self(bbox).center();
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();el.click();}})()"
        )
    }

    fn fill_js(bbox: [i32; 4], value: &str, submit: bool) -> String {
        let (cx, cy) = Self(bbox).center();
        let encoded = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
        let submit_js = if submit {
            "if(el.form&&typeof el.form.requestSubmit==='function'){el.form.requestSubmit();}else{el.dispatchEvent(new KeyboardEvent('keydown',{key:'Enter',code:'Enter',bubbles:true}));}"
        } else {
            ""
        };
        format!(
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();const proto=el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;const setter=Object.getOwnPropertyDescriptor(proto,'value')?.set;if(setter){{setter.call(el,{encoded});}}else if('value' in el){{el.value={encoded};}}else{{el.textContent={encoded};}}el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));{submit_js}}})()"
        )
    }

    fn center(self) -> (i32, i32) {
        (self.0[0] + self.0[2] / 2, self.0[1] + self.0[3] / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_scripts_target_bbox_center_and_escape_values() {
        let click = InteractionScript::click_js([100, 200, 80, 40]);
        assert!(click.contains("elementFromPoint(140,220)"));
        assert!(click.contains("el.click()"));

        let fill = InteractionScript::fill_js([10, 20, 100, 30], "Paris \"CDG\"", true);
        assert!(fill.contains("elementFromPoint(60,35)"));
        assert!(fill.contains(r#""Paris \"CDG\"""#));
        assert!(fill.contains("requestSubmit"));
    }
}
