use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands, SystemParam};
use vmux_cef::prelude::Browsers;
use vmux_contract::browser::{
    BrowserClickRequest, BrowserFillRequest, BrowserHoverRequest, BrowserInteractResponse,
    BrowserPressKeyRequest, BrowserScrollRequest, BrowserScrollResponse, BrowserSelectRequest,
    BrowserSnapshotRequest,
};
use vmux_contract::layout::pane::LeafPane;
use vmux_contract::layout::stack::{FocusedStack, LayoutFocus, LiveStack};
use vmux_contract::layout::surface::{Browser, StackSurface, SurfaceBlocked};
use vmux_contract::terminal::{ProcessExited, Terminal};
use vmux_ecs::{LastActivatedAt, PageMetadata, PageTransition};

use crate::page_backend::{PageDocRevision, PageScriptDispatch};
use crate::snapshot::LastSnapshotRefs;
use crate::targets::{BrowserTarget, BrowserTargetKind};
pub use vmux_contract::browser::SensitivePaneMask;
use vmux_page::webview::cookie_consent::{AUTO_REJECT_COOKIE_BANNERS_JS, CookieConsentUrl};
use vmux_page::webview::scripts::{
    ClickScript, FillScript, HoverScript, InteractionScript, KeyChordScript, ScrollScript,
    SelectScript, ViewportBoundsCheck,
};

pub(crate) struct ScrollPlugin;

#[derive(SystemParam)]
pub(crate) struct PageInteractionTargets<'w, 's> {
    active: FocusedStack<'w, 's>,
    panes: Query<'w, 's, Entity, LeafPane>,
    stacks: Query<'w, 's, (Entity, &'static LastActivatedAt), LiveStack>,
    focus: LayoutFocus<'w, 's>,
    surfaces: StackSurface<'w, 's>,
    browsers:
        Query<'w, 's, (&'static ChildOf, Has<SurfaceBlocked>, Has<PageTransition>), With<Browser>>,
    terminals: Query<'w, 's, (), (With<Terminal>, Without<ProcessExited>)>,
    metadata: Query<'w, 's, &'static PageMetadata>,
    masked: Query<'w, 's, (), With<SensitivePaneMask>>,
    refs_q: Query<'w, 's, &'static LastSnapshotRefs>,
    revisions: Query<'w, 's, &'static PageDocRevision>,
}

impl PageInteractionTargets<'_, '_> {
    fn is_settled_webview(&self, webview: Entity) -> bool {
        let Ok((parent, blocked, transitioning)) = self.browsers.get(webview) else {
            return false;
        };
        !blocked && !transitioning && self.surfaces.is_settled(parent.parent(), webview)
    }

    pub(crate) fn resolve_target(
        &self,
        webview: Option<Entity>,
        pane: Option<&str>,
    ) -> Option<Entity> {
        if let Some(webview) = webview {
            return self.is_settled_webview(webview).then_some(webview);
        }
        let resolved_pane = |pane: Option<&str>| {
            let target = match pane {
                Some(raw) => BrowserTarget::try_from(raw)
                    .ok()
                    .filter(|target| match target.kind {
                        BrowserTargetKind::Pane => self.panes.contains(target.entity),
                        BrowserTargetKind::Stack => self.stacks.contains(target.entity),
                    }),
                None => self
                    .active
                    .local()
                    .pane
                    .filter(|pane| self.panes.contains(*pane))
                    .map(|entity| BrowserTarget {
                        kind: BrowserTargetKind::Pane,
                        entity,
                    }),
            }?;
            let stack = match target.kind {
                BrowserTargetKind::Pane => self.focus.stack(target.entity),
                BrowserTargetKind::Stack => Some(target.entity),
            }?;
            let entity = self.surfaces.current(stack)?;
            (!self.terminals.contains(entity) && self.is_settled_webview(entity)).then_some(entity)
        };
        if pane.is_some() {
            return resolved_pane(pane);
        }
        resolved_pane(None).or_else(|| {
            self.stacks
                .iter()
                .filter_map(|(stack, timestamp)| {
                    let entity = self.surfaces.current(stack)?;
                    if self.terminals.contains(entity) {
                        return None;
                    }
                    Some((entity, timestamp.0))
                })
                .max_by_key(|&(_, timestamp)| timestamp)
                .map(|(entity, _)| entity)
                .filter(|webview| self.is_settled_webview(*webview))
        })
    }

    pub(crate) fn resolve_webview(&self, pane: Option<&str>) -> Option<Entity> {
        self.resolve_target(None, pane)
    }

    pub(crate) fn is_read_only(&self, webview: Entity) -> bool {
        if self.masked.contains(webview) {
            return true;
        }
        self.metadata
            .get(webview)
            .ok()
            .is_some_and(|meta| bool::from(vmux_contract::browser::SensitiveUrl(&meta.url)))
    }

    fn resolve_ref(&self, tool: &str, webview: Entity, reference: u32) -> Result<[i32; 4], String> {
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
        if !bool::from(ViewportBoundsCheck(InteractionScript(bbox), last.viewport)) {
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
                PostUpdate,
                (
                    run_scrolls,
                    run_clicks,
                    run_fills,
                    run_press_keys,
                    run_hovers,
                    run_selects,
                    auto_reject_banners,
                )
                    .in_set(crate::BrowserSystemSet::Scroll),
            );
    }
}

fn auto_reject_banners(
    mut loaded: PopulatedMessageReader<crate::WebviewLoadCompleted>,
    setting: Option<Single<&crate::AutoRejectCookiesSetting>>,
    metadata: Query<&PageMetadata>,
    If(browsers): If<NonSend<Browsers>>,
) {
    if setting.is_some_and(|flag| !flag.0) {
        return;
    }
    for event in loaded.read() {
        let Ok(meta) = metadata.get(event.webview) else {
            continue;
        };
        if bool::from(CookieConsentUrl(&meta.url)) {
            browsers.execute_js(&event.webview, AUTO_REJECT_COOKIE_BANNERS_JS);
        }
    }
}

fn run_scrolls(
    mut reader: PopulatedMessageReader<BrowserScrollRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let webview = targets.resolve_webview(request.pane.as_deref());
        if let Some(webview) = webview {
            let anchor = match request.reference {
                Some(reference) => {
                    match targets.resolve_ref("browser_scroll", webview, reference) {
                        Ok(bbox) => Some(bbox),
                        Err(error) => {
                            scroll_writer.write(BrowserScrollResponse {
                                request_id: request.request_id,
                                result: Err(error),
                            });
                            continue;
                        }
                    }
                }
                None => None,
            };
            let js = String::from(ScrollScript {
                to: request.to.as_deref(),
                delta: request.delta,
                anchor,
            });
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
    mut reader: PopulatedMessageReader<BrowserClickRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_click: target page is unavailable".to_string()),
            });
            continue;
        };
        if targets.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_click: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let bbox = match targets.resolve_ref("browser_click", webview, request.reference) {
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
            script: String::from(ClickScript(bbox)),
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
    mut reader: PopulatedMessageReader<BrowserFillRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_fill: target page is unavailable".to_string()),
            });
            continue;
        };
        if targets.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_fill: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let bbox = match targets.resolve_ref("browser_fill", webview, request.reference) {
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
            script: String::from(FillScript {
                bbox,
                value: &request.value,
                submit: request.submit,
            }),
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
    mut reader: PopulatedMessageReader<BrowserPressKeyRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_press_key: target page is unavailable".to_string()),
            });
            continue;
        };
        if targets.is_read_only(webview) {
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
            Some(reference) => match targets.resolve_ref("browser_press_key", webview, reference) {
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
            script: String::from(KeyChordScript {
                chord: &request.key,
                anchor: bbox,
            }),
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
    mut reader: PopulatedMessageReader<BrowserHoverRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_hover: target page is unavailable".to_string()),
            });
            continue;
        };
        let bbox = match targets.resolve_ref("browser_hover", webview, request.reference) {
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
            script: String::from(HoverScript(bbox)),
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
    mut reader: PopulatedMessageReader<BrowserSelectRequest>,
    targets: PageInteractionTargets,
    mut scripts: MessageWriter<PageScriptDispatch>,
    mut snap_writer: MessageWriter<BrowserSnapshotRequest>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let Some(webview) = targets.resolve_webview(request.pane.as_deref()) else {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err("browser_select: target page is unavailable".to_string()),
            });
            continue;
        };
        if targets.is_read_only(webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result: Err(
                    "browser_select: blocked on sensitive/banking page — read-only privacy boundary active"
                        .to_string(),
                ),
            });
            continue;
        }
        let bbox = match targets.resolve_ref("browser_select", webview, request.reference) {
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
            script: String::from(SelectScript {
                bbox,
                value: &request.value,
            }),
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
        let click = String::from(ClickScript([100, 200, 80, 40]));
        assert!(click.contains("elementFromPoint(140,220)"));
        assert!(click.contains("el.click()"));

        let fill = String::from(FillScript {
            bbox: [10, 20, 100, 30],
            value: "Paris \"CDG\"",
            submit: true,
        });
        assert!(fill.contains("elementFromPoint(60,35)"));
        assert!(fill.contains(r#""Paris \"CDG\"""#));
        assert!(fill.contains("requestSubmit"));

        let hover = String::from(HoverScript([10, 20, 40, 20]));
        assert!(hover.contains("elementFromPoint(30,30)"));
        assert!(hover.contains("mouseover"));

        let select = String::from(SelectScript {
            bbox: [10, 20, 100, 30],
            value: "Dark",
        });
        assert!(select.contains("HTMLSelectElement"));
        assert!(select.contains("\"Dark\""));

        let key = String::from(KeyChordScript {
            chord: "Meta+Shift+k",
            anchor: None,
        });
        assert!(key.contains("metaKey:true"));
        assert!(key.contains("shiftKey:true"));
        assert!(key.contains("key:\"k\""));

        let scroll = String::from(ScrollScript {
            to: None,
            delta: Some(400),
            anchor: Some([10, 20, 40, 20]),
        });
        assert!(scroll.contains("elementFromPoint(30,30)"));
        assert!(scroll.contains("scrollTop+=400"));
    }

    #[test]
    fn sensitive_url_policy_detects_banking_and_billing_pages() {
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://billing.stripe.com/p/login"
        )));
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://mybank.example.com/accounts"
        )));
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://app.example.com/settings/invoices"
        )));
        assert!(!bool::from(vmux_contract::browser::SensitiveUrl(
            "https://en.wikipedia.org/wiki/Budget"
        )));
        assert!(!bool::from(vmux_contract::browser::SensitiveUrl(
            "vmux://knowledge/"
        )));
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://chase.com/login"
        )));
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://coinbase.com/trade"
        )));
        assert!(bool::from(vmux_contract::browser::SensitiveUrl(
            "https://app.example.com/transfer"
        )));
    }

    #[test]
    fn fill_js_guards_input_and_textarea_prototypes() {
        let fill = String::from(FillScript {
            bbox: [10, 20, 100, 30],
            value: "hello",
            submit: false,
        });
        assert!(fill.contains(
            "el instanceof HTMLInputElement?HTMLInputElement.prototype:el instanceof HTMLTextAreaElement?HTMLTextAreaElement.prototype:null"
        ));
    }

    #[test]
    fn interaction_viewport_check_rejects_right_and_bottom_out_of_bounds() {
        let viewport = Some((1280, 720));
        assert!(bool::from(ViewportBoundsCheck(
            InteractionScript([100, 100, 40, 20]),
            viewport
        )));
        assert!(!bool::from(ViewportBoundsCheck(
            InteractionScript([-40, 100, 20, 20]),
            viewport
        )));
        assert!(!bool::from(ViewportBoundsCheck(
            InteractionScript([1280, 100, 40, 20]),
            viewport
        )));
        assert!(!bool::from(ViewportBoundsCheck(
            InteractionScript([100, 720, 40, 20]),
            viewport
        )));
    }
}
