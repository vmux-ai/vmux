use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_ecs::PageMetadata;
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserInteractResponse, BrowserScrollRequest,
    BrowserSnapshotRequest,
};

use crate::snapshot::{BrowserTarget, LastSnapshotRefs};
pub use vmux_ecs::browser::SensitivePaneMask;

pub(crate) struct ScrollPlugin;

#[derive(SystemParam)]
struct SensitivePageGuard<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata>,
    masked: Query<'w, 's, (), With<SensitivePaneMask>>,
}

impl SensitivePageGuard<'_, '_> {
    fn is_read_only(&self, webview: Entity) -> bool {
        if self.masked.contains(webview) {
            return true;
        }
        self.metadata
            .get(webview)
            .ok()
            .is_some_and(|meta| Self::is_sensitive_url(&meta.url))
    }

    fn is_sensitive_url(url: &str) -> bool {
        vmux_ecs::browser::SensitiveUrl(url).is_sensitive()
    }
}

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
                (run_scrolls, run_clicks, run_fills, auto_reject_banners)
                    .in_set(crate::BrowserSystemSet::Scroll)
                    .after(crate::BrowserSystemSet::DrivePendingNavigationSnapshots)
                    .after(vmux_command::WriteCommandRequests),
            );
    }
}

fn auto_reject_banners(
    mut loaded: MessageReader<crate::WebviewLoadCompleted>,
    setting: Option<Single<&vmux_setting::AutoRejectCookiesSetting>>,
    metadata: Query<&PageMetadata>,
    browsers: NonSend<Browsers>,
) {
    if setting.is_some_and(|flag| !flag.0) {
        return;
    }
    for event in loaded.read() {
        let Ok(meta) = metadata.get(event.webview) else {
            continue;
        };
        if crate::cookie_consent::CookieConsentUrl(&meta.url).should_inject() {
            browsers.execute_js(
                &event.webview,
                crate::cookie_consent::AUTO_REJECT_COOKIE_BANNERS_JS,
            );
        }
    }
}

fn run_scrolls(
    mut reader: MessageReader<BrowserScrollRequest>,
    surfaces: crate::surface_bridge::BrowserSurface,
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
            surfaces.execute_js(webview, &js);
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
    surfaces: crate::surface_bridge::BrowserSurface,
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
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
        if sensitive.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_click: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let Some((bbox, viewport)) = refs_q.get(webview).ok().and_then(|last| {
            last.refs
                .get(&request.reference)
                .copied()
                .map(|bbox| (bbox, last.viewport))
        }) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_click: unknown ref {} — call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        };
        if !InteractionScript(bbox).in_viewport(viewport) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_click: ref {} is outside the viewport — scroll into view and call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        }
        let js = InteractionScript::click_js(bbox);
        surfaces.execute_js(webview, &js);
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
    surfaces: crate::surface_bridge::BrowserSurface,
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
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
        if sensitive.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_fill: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let Some((bbox, viewport)) = refs_q.get(webview).ok().and_then(|last| {
            last.refs
                .get(&request.reference)
                .copied()
                .map(|bbox| (bbox, last.viewport))
        }) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_fill: unknown ref {} — call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        };
        if !InteractionScript(bbox).in_viewport(viewport) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(format!(
                    "browser_fill: ref {} is outside the viewport — scroll into view and call browser_snapshot first",
                    request.reference
                )),
            });
            continue;
        }
        let js = InteractionScript::fill_js(bbox, &request.value, request.submit);
        surfaces.execute_js(webview, &js);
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
            "(()=>{{const el=document.elementFromPoint({cx},{cy});if(!el)return;el.scrollIntoView({{block:'center'}});if(typeof el.focus==='function')el.focus();const proto=el instanceof HTMLInputElement?HTMLInputElement.prototype:el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:null;const setter=proto?Object.getOwnPropertyDescriptor(proto,'value')?.set:null;if(setter){{setter.call(el,{encoded});}}else if('value' in el){{el.value={encoded};}}else{{el.textContent={encoded};}}el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));{submit_js}}})()"
        )
    }

    fn center(self) -> (i32, i32) {
        (
            self.0[0].saturating_add(self.0[2] / 2),
            self.0[1].saturating_add(self.0[3] / 2),
        )
    }

    fn in_viewport(self, viewport: Option<(i32, i32)>) -> bool {
        let (cx, cy) = self.center();
        if cx < 0 || cy < 0 {
            return false;
        }
        viewport.is_none_or(|(width, height)| cx < width && cy < height)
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

    #[test]
    fn sensitive_url_policy_detects_banking_and_billing_pages() {
        assert!(SensitivePageGuard::is_sensitive_url(
            "https://billing.stripe.com/p/login"
        ));
        assert!(SensitivePageGuard::is_sensitive_url(
            "https://mybank.example.com/accounts"
        ));
        assert!(SensitivePageGuard::is_sensitive_url(
            "https://app.example.com/settings/invoices"
        ));
        assert!(!SensitivePageGuard::is_sensitive_url(
            "https://en.wikipedia.org/wiki/Budget"
        ));
        assert!(!SensitivePageGuard::is_sensitive_url("vmux://knowledge/"));
        assert!(vmux_ecs::browser::SensitiveUrl("https://chase.com/login").is_sensitive());
        assert!(vmux_ecs::browser::SensitiveUrl("https://coinbase.com/trade").is_sensitive());
        assert!(vmux_ecs::browser::SensitiveUrl("https://app.example.com/transfer").is_sensitive());
    }

    #[test]
    fn fill_js_guards_input_and_textarea_prototypes() {
        let fill = InteractionScript::fill_js([10, 20, 100, 30], "hello", false);
        assert!(fill.contains(
            "el instanceof HTMLInputElement?HTMLInputElement.prototype:el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:null"
        ));
    }

    #[test]
    fn interaction_viewport_check_rejects_right_and_bottom_out_of_bounds() {
        let viewport = Some((1280, 720));
        assert!(InteractionScript([100, 100, 40, 20]).in_viewport(viewport));
        assert!(!InteractionScript([-40, 100, 20, 20]).in_viewport(viewport));
        assert!(!InteractionScript([1280, 100, 40, 20]).in_viewport(viewport));
        assert!(!InteractionScript([100, 720, 40, 20]).in_viewport(viewport));
    }
}
