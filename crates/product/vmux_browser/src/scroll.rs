use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;
use vmux_ecs::PageMetadata;
use vmux_ecs::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserHoverRequest, BrowserInteractResponse,
    BrowserPressKeyRequest, BrowserScrollRequest, BrowserScrollResponse, BrowserSelectRequest,
    BrowserSnapshotRequest,
};

use crate::page_backend::{PageDocRevision, PageScriptDispatch};
use crate::page_scripts::{InteractionScript, KeyChordScript, ScrollScript};
use crate::snapshot::{BrowserTarget, LastSnapshotRefs};
pub use vmux_ecs::browser::SensitivePaneMask;

pub(crate) struct ScrollPlugin;

#[derive(SystemParam)]
pub(crate) struct SensitivePageGuard<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata>,
    masked: Query<'w, 's, (), With<SensitivePaneMask>>,
}

impl SensitivePageGuard<'_, '_> {
    pub(crate) fn is_read_only(&self, webview: Entity) -> bool {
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

#[derive(SystemParam)]
struct RefResolver<'w, 's> {
    refs_q: Query<'w, 's, &'static LastSnapshotRefs>,
    revisions: Query<'w, 's, &'static PageDocRevision>,
}

impl RefResolver<'_, '_> {
    fn resolve(&self, tool: &str, webview: Entity, reference: u32) -> Result<[i32; 4], String> {
        let current = self.revisions.get(webview).copied().unwrap_or_default();
        let Some(last) = self.refs_q.get(webview).ok() else {
            return Err(format!(
                "{tool}: unknown ref {reference} — call browser_snapshot first"
            ));
        };
        if last.doc_revision != current {
            return Err(format!(
                "{tool}: snapshot ref {reference} is stale after navigation — call browser_snapshot again"
            ));
        }
        let Some(bbox) = last.refs.get(&reference).copied() else {
            return Err(format!(
                "{tool}: unknown ref {reference} — call browser_snapshot first"
            ));
        };
        if !InteractionScript(bbox).in_viewport(last.viewport) {
            return Err(format!(
                "{tool}: ref {reference} is outside the viewport — scroll into view and call browser_snapshot first"
            ));
        }
        Ok(bbox)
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
            .add_message::<BrowserPressKeyRequest>()
            .add_message::<BrowserHoverRequest>()
            .add_message::<BrowserSelectRequest>()
            .add_systems(
                Update,
                (
                    run_scrolls,
                    run_clicks,
                    run_fills,
                    run_press_keys,
                    run_hovers,
                    run_selects,
                    auto_reject_banners,
                )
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
    browsers: Option<NonSend<Browsers>>,
) {
    let Some(browsers) = browsers else {
        return;
    };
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
    targets: BrowserTarget,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let webview = targets.resolve(None, request.pane.as_deref());
        if let Some(webview) = webview {
            let anchor = match request.reference {
                Some(reference) => match refs.resolve("browser_scroll", webview, reference) {
                    Ok(bbox) => Some(bbox),
                    Err(error) => {
                        scroll_writer.write(BrowserScrollResponse {
                            request_id: request.request_id,
                            result: Err(error),
                        });
                        continue;
                    }
                },
                None => None,
            };
            let js = ScrollScript {
                to: request.to.as_deref(),
                delta: request.delta,
                anchor,
            }
            .to_js();
            scripts.write(PageScriptDispatch {
                webview,
                script: js,
            });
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
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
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
        let bbox = match refs.resolve("browser_click", webview, request.reference) {
            Ok(bbox) => bbox,
            Err(error) => {
                interact_writer.write(BrowserInteractResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        scripts.write(PageScriptDispatch {
            webview,
            script: InteractionScript::click_js(bbox),
        });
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
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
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
        let bbox = match refs.resolve("browser_fill", webview, request.reference) {
            Ok(bbox) => bbox,
            Err(error) => {
                interact_writer.write(BrowserInteractResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        scripts.write(PageScriptDispatch {
            webview,
            script: InteractionScript::fill_js(bbox, &request.value, request.submit),
        });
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

fn run_press_keys(
    mut reader: MessageReader<BrowserPressKeyRequest>,
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_press_key: target page is unavailable".to_string()),
            });
            continue;
        };
        if sensitive.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_press_key: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let bbox = match request.reference {
            Some(reference) => match refs.resolve("browser_press_key", webview, reference) {
                Ok(bbox) => Some(bbox),
                Err(error) => {
                    interact_writer.write(BrowserInteractResponse {
                        request_id: request.request_id,
                        result: Err(error),
                    });
                    continue;
                }
            },
            None => None,
        };
        scripts.write(PageScriptDispatch {
            webview,
            script: KeyChordScript {
                chord: &request.key,
                anchor: bbox,
            }
            .to_js(),
        });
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

fn run_hovers(
    mut reader: MessageReader<BrowserHoverRequest>,
    targets: BrowserTarget,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_hover: target page is unavailable".to_string()),
            });
            continue;
        };
        let bbox = match refs.resolve("browser_hover", webview, request.reference) {
            Ok(bbox) => bbox,
            Err(error) => {
                interact_writer.write(BrowserInteractResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        scripts.write(PageScriptDispatch {
            webview,
            script: InteractionScript::hover_js(bbox),
        });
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

fn run_selects(
    mut reader: MessageReader<BrowserSelectRequest>,
    targets: BrowserTarget,
    sensitive: SensitivePageGuard,
    refs: RefResolver,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve(None, request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_select: target page is unavailable".to_string()),
            });
            continue;
        };
        if sensitive.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_select: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let bbox = match refs.resolve("browser_select", webview, request.reference) {
            Ok(bbox) => bbox,
            Err(error) => {
                interact_writer.write(BrowserInteractResponse {
                    request_id: request.request_id,
                    result: Err(error),
                });
                continue;
            }
        };
        scripts.write(PageScriptDispatch {
            webview,
            script: InteractionScript::select_js(bbox, &request.value),
        });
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

        let hover = InteractionScript::hover_js([10, 20, 40, 20]);
        assert!(hover.contains("elementFromPoint(30,30)"));
        assert!(hover.contains("mouseover"));

        let select = InteractionScript::select_js([10, 20, 100, 30], "Dark");
        assert!(select.contains("HTMLSelectElement"));
        assert!(select.contains("\"Dark\""));

        let key = KeyChordScript {
            chord: "Meta+Shift+k",
            anchor: None,
        }
        .to_js();
        assert!(key.contains("metaKey:true"));
        assert!(key.contains("shiftKey:true"));
        assert!(key.contains("key:\"k\""));

        let scroll = ScrollScript {
            to: None,
            delta: Some(400),
            anchor: Some([10, 20, 40, 20]),
        }
        .to_js();
        assert!(scroll.contains("elementFromPoint(30,30)"));
        assert!(scroll.contains("scrollTop+=400"));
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
