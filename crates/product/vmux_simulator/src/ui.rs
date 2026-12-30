#![allow(non_snake_case)]

use crate::event::{
    HardwareButton, SimulatorClipboardCopyRequest, SimulatorClipboardCutRequest,
    SimulatorClipboardPasteRequest, SimulatorClipboardSelectAllRequest,
    SimulatorInputHardwareButtonRequest, SimulatorInputKeyRequest,
    SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest, SimulatorKeyModifiers,
    SimulatorSoftwareKeyboard, SimulatorTouch, SimulatorTouchPhase, SimulatorUiState,
};
use crate::url::SimulatorRoute;
use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use logs_pane::SimulatorLogsPane;
use mirror::{Mirror, PointerRelease};
use vmux_ui::MasterDetailShell;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use waiting::Waiting;

mod keyboard;
mod logs_pane;
mod mirror;
mod waiting;

#[cfg(feature = "host")]
#[vmux_page::page(
    component = Page,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::event::SimulatorUiState],
    subtree,
    takes = vmux_ecs::PageMetadata
)]
pub(crate) struct SimulatorPage;

#[component]
pub fn Page() -> Element {
    use_theme();
    let ready = use_ui_state::<SimulatorUiState>().state;
    let route = try_consume_context::<vmux_ecs::PageMetadata>()
        .and_then(|metadata| SimulatorRoute::try_from(metadata.url.as_str()).ok());

    let announced = ready();
    let inspector = (announced.port != 0).then(|| {
        rsx! {
            SimulatorLogsPane {
                filter: announced.logs_filter.clone(),
                lines: announced.console_logs.clone(),
            }
        }
    });
    rsx! {
        MasterDetailShell {
            sidebar_open: false,
            sidebar: rsx! {},
            detail_label: translate("simulator-title"),
            inspector_label: translate("simulator-logs-title"),
            inspector_width: 480,
            min_inspector_width: 320,
            max_inspector_width: 600,
            inspector_open: announced.logs_open,
            class: "h-screen w-screen".to_string(),
            detail_class: "items-center justify-center".to_string(),
            inspector_class: "bg-surface-elevated".to_string(),
            inspector,
            detail: rsx! {
                if announced.port == 0 {
                    Waiting {
                        route,
                        status: announced.status,
                        error: announced.error,
                    }
                } else {
                    Mirror {
                        key: "{announced.port}-{announced.capability}",
                        port: announced.port,
                        capability: announced.capability.clone(),
                        device_name: announced.device_name.clone(),
                        frame_width: announced.frame_width,
                        frame_height: announced.frame_height,
                        recording: announced.recording,
                        has_baseline: !announced.baseline_path.is_empty(),
                        diff_ratio_bps: announced.diff_ratio_bps,
                        diff_status: announced.diff_status.clone(),
                        logs_open: announced.logs_open,
                    }
                }
            },
        }
    }
}

#[derive(Clone)]
struct CanvasStream {
    canvas_id: String,
    loader_id: String,
    device_label_id: String,
    port: u16,
    capability: String,
    width: u32,
    height: u32,
}

impl From<(u16, String, u32, u32)> for CanvasStream {
    fn from((port, capability, width, height): (u16, String, u32, u32)) -> Self {
        Self {
            canvas_id: format!("simulator-stream-{capability}"),
            loader_id: format!("simulator-loader-{capability}"),
            device_label_id: format!("simulator-device-{capability}"),
            port,
            capability,
            width,
            height,
        }
    }
}

impl From<&CanvasStream> for String {
    fn from(stream: &CanvasStream) -> Self {
        format!(
            r#"
const key = "{canvas_id}";
const streams = globalThis.__vmuxSimulatorStreams ??= new Map();
streams.get(key)?.abort();
const controller = new AbortController();
streams.set(key, controller);
const reveal = () => {{
  document.getElementById("{loader_id}")?.classList.add("hidden");
  document.getElementById("{canvas_id}")?.classList.replace("opacity-0", "opacity-100");
  const label = document.getElementById("{device_label_id}");
  label?.classList.remove("opacity-0");
  label?.classList.add("opacity-100");
}};
const decodeFrame = bytes => new Promise((resolve, reject) => {{
  const url = URL.createObjectURL(new Blob([bytes], {{ type: "image/jpeg" }}));
  const image = new Image();
  image.onload = () => resolve({{ image, url }});
  image.onerror = () => {{
    URL.revokeObjectURL(url);
    reject(new Error("simulator frame could not be decoded"));
  }};
  image.src = url;
}});
(async () => {{
try {{
  const canvas = document.getElementById(key);
  const context = canvas?.getContext("2d", {{ alpha: false, desynchronized: true }});
  if (!canvas || !context) throw new Error("simulator canvas is unavailable");
  let generation = 0;
  let first = true;
  let failures = 0;
  let reportedFailure = false;
  while (!controller.signal.aborted) {{
    try {{
      const frameUrl = `/__simulator-frame?port={port}&capability={capability}&after=${{generation}}`;
      const response = await fetch(frameUrl, {{ signal: controller.signal, cache: "no-store" }});
      if (!response.ok) throw new Error(`simulator stream failed: ${{response.status}}`);
      const payload = new Uint8Array(await response.arrayBuffer());
      if (payload.length < 9) throw new Error("simulator frame was empty");
      const generationView = new DataView(payload.buffer, payload.byteOffset, 8);
      generation = generationView.getUint32(0, true) + generationView.getUint32(4, true) * 4294967296;
      const decoded = await decodeFrame(payload.subarray(8));
      try {{
        if (!canvas.isConnected) {{
          controller.abort();
          break;
        }}
        context.drawImage(decoded.image, 0, 0, {width}, {height});
      }} finally {{
        URL.revokeObjectURL(decoded.url);
      }}
      failures = 0;
      reportedFailure = false;
      if (first) {{
        first = false;
        reveal();
      }}
    }} catch (error) {{
      if (controller.signal.aborted) break;
      if (!reportedFailure) {{
        console.error(error?.stack || error?.message || String(error));
        reportedFailure = true;
      }}
      failures += 1;
      const delay = Math.min(1000, 100 * 2 ** Math.min(failures, 3));
      await new Promise(resolve => setTimeout(resolve, delay));
    }}
  }}
}} catch (error) {{
  if (!controller.signal.aborted) {{
    console.error(error?.stack || error?.message || String(error));
  }}
}} finally {{
  if (streams.get(key) === controller) streams.delete(key);
}}
}})();
"#,
            canvas_id = stream.canvas_id,
            loader_id = stream.loader_id,
            device_label_id = stream.device_label_id,
            port = stream.port,
            capability = stream.capability,
            width = stream.width,
            height = stream.height,
        )
    }
}

struct SimulatorKeyEvent {
    key: String,
    code: String,
    modifiers: Modifiers,
}

impl From<&Event<KeyboardData>> for SimulatorKeyEvent {
    fn from(event: &Event<KeyboardData>) -> Self {
        Self {
            key: event.key().to_string(),
            code: event.code().to_string(),
            modifiers: event.modifiers(),
        }
    }
}

impl From<SimulatorKeyEvent> for bool {
    fn from(event: SimulatorKeyEvent) -> Self {
        let meta_only = event.modifiers.meta()
            && !event.modifiers.ctrl()
            && !event.modifiers.alt()
            && !event.modifiers.shift();
        if meta_only && event.key.eq_ignore_ascii_case("k") {
            let _ = send(&SimulatorSoftwareKeyboard);
            return true;
        }
        if meta_only {
            match event.key.to_ascii_lowercase().as_str() {
                "a" => {
                    let _ = send(&SimulatorClipboardSelectAllRequest);
                    return true;
                }
                "c" => {
                    let _ = send(&SimulatorClipboardCopyRequest);
                    return true;
                }
                "x" => {
                    let _ = send(&SimulatorClipboardCutRequest);
                    return true;
                }
                "v" => {
                    let _ = send(&SimulatorClipboardPasteRequest);
                    return true;
                }
                "h" => {
                    let _ = send(&SimulatorInputHardwareButtonRequest {
                        button: HardwareButton::Home,
                    });
                    return true;
                }
                "l" => {
                    let _ = send(&SimulatorInputHardwareButtonRequest {
                        button: HardwareButton::Lock,
                    });
                    return true;
                }
                "s" => {
                    let _ = send(&SimulatorInputHardwareButtonRequest {
                        button: HardwareButton::Siri,
                    });
                    return true;
                }
                _ => {}
            }
        }
        let modifiers = SimulatorKeyModifiers {
            control: event.modifiers.ctrl(),
            shift: event.modifiers.shift(),
            alt: event.modifiers.alt(),
            meta: event.modifiers.meta(),
        };
        if modifiers != SimulatorKeyModifiers::default() {
            let Ok(request) =
                SimulatorInputModifiedKeyRequest::try_from((event.code.as_str(), modifiers))
            else {
                return false;
            };
            let _ = send(&request);
            return true;
        }
        if let Ok(request) = SimulatorInputKeyRequest::try_from(event.key.as_str()) {
            let _ = send(&request);
            return true;
        }
        let Ok(request) = SimulatorInputTextRequest::try_from(event.key.as_str()) else {
            return false;
        };
        let _ = send(&request);
        true
    }
}

#[derive(Clone, Copy)]
struct PointerSession {
    origin: (f64, f64),
    size: (f64, f64),
    start: (f32, f32),
    last: (f32, f32),
    home_candidate: bool,
    home: bool,
    touch_started: bool,
    emitted_touch: Option<(SimulatorTouchPhase, (f32, f32))>,
}

impl PointerSession {
    const HOME_ACTIVATION_DISTANCE: f32 = 0.03;
    const HOME_COMPLETION_DISTANCE: f32 = 0.08;
    const HOME_START_Y: f32 = 0.88;
}

impl TryFrom<(&Event<PointerData>, (f64, f64))> for PointerSession {
    type Error = ();

    fn try_from((event, size): (&Event<PointerData>, (f64, f64))) -> Result<Self, Self::Error> {
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return Err(());
        }
        let client = event.client_coordinates();
        let local = event.element_coordinates();
        let origin = (client.x - local.x, client.y - local.y);
        let point = (
            ((client.x - origin.0) / size.0).clamp(0.0, 1.0) as f32,
            ((client.y - origin.1) / size.1).clamp(0.0, 1.0) as f32,
        );
        let home_candidate = point.1 >= Self::HOME_START_Y;
        let touch_started = !home_candidate;
        Ok(Self {
            origin,
            size,
            start: point,
            last: point,
            home_candidate,
            home: false,
            touch_started,
            emitted_touch: touch_started.then_some((SimulatorTouchPhase::Down, point)),
        })
    }
}

impl TryFrom<(PointerSession, ClientPoint)> for PointerSession {
    type Error = ();

    fn try_from((mut session, point): (PointerSession, ClientPoint)) -> Result<Self, Self::Error> {
        if session.size.0 <= 0.0 || session.size.1 <= 0.0 {
            return Err(());
        }
        let point = (
            ((point.x - session.origin.0) / session.size.0).clamp(0.0, 1.0) as f32,
            ((point.y - session.origin.1) / session.size.1).clamp(0.0, 1.0) as f32,
        );
        if point == session.last {
            return Err(());
        }
        session.last = point;
        let dx = session.last.0 - session.start.0;
        let dy = session.last.1 - session.start.1;
        let activates_home =
            session.home_candidate && dy < -Self::HOME_ACTIVATION_DISTANCE && dy.abs() > dx.abs();
        if !session.home && activates_home {
            session.home = true;
            session.emitted_touch = None;
            return Ok(session);
        }
        let distance = (dx.powi(2) + dy.powi(2)).sqrt();
        let rejects_home = session.home_candidate
            && distance >= Self::HOME_ACTIVATION_DISTANCE
            && (dy >= 0.0 || dx.abs() >= dy.abs());
        if rejects_home {
            session.home_candidate = false;
            session.home = false;
            session.touch_started = true;
            session.emitted_touch = Some((SimulatorTouchPhase::Down, session.start));
            return Ok(session);
        }
        session.emitted_touch = session
            .touch_started
            .then_some((SimulatorTouchPhase::Move, session.last));
        Ok(session)
    }
}

impl From<(PointerSession, ClientPoint)> for PointerRelease {
    fn from((mut session, point): (PointerSession, ClientPoint)) -> Self {
        if session.size.0 > 0.0 && session.size.1 > 0.0 {
            session.last = (
                ((point.x - session.origin.0) / session.size.0).clamp(0.0, 1.0) as f32,
                ((point.y - session.origin.1) / session.size.1).clamp(0.0, 1.0) as f32,
            );
        }
        if !session.home {
            let (phase, target) = if !session.touch_started {
                (SimulatorTouchPhase::Tap, session.start)
            } else {
                (SimulatorTouchPhase::Up, session.last)
            };
            return Self {
                touch: Some(SimulatorTouch {
                    phase,
                    x: target.0,
                    y: target.1,
                }),
                home: false,
            };
        }
        let dx = session.last.0 - session.start.0;
        let dy = session.last.1 - session.start.1;
        if dy < -PointerSession::HOME_COMPLETION_DISTANCE && dy.abs() > dx.abs() {
            Self {
                touch: None,
                home: true,
            }
        } else {
            Self::default()
        }
    }
}

impl From<PointerSession> for PointerRelease {
    fn from(session: PointerSession) -> Self {
        if session.home || !session.touch_started {
            Self::default()
        } else {
            Self {
                touch: Some(SimulatorTouch {
                    phase: SimulatorTouchPhase::Cancel,
                    x: session.last.0,
                    y: session.last.1,
                }),
                home: false,
            }
        }
    }
}

impl From<PointerSession> for f32 {
    fn from(session: PointerSession) -> Self {
        if !session.home {
            return 0.0;
        }
        ((session.start.1 - session.last.1) / 0.35).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rejected_home_gesture_finishes_its_fallback_touch() {
        let session = PointerSession {
            origin: (0.0, 0.0),
            size: (100.0, 100.0),
            start: (0.5, 0.95),
            last: (0.5, 0.95),
            home_candidate: true,
            home: false,
            touch_started: false,
            emitted_touch: None,
        };
        let session = PointerSession::try_from((session, ClientPoint::new(50.0, 90.0)))
            .expect("home activation");
        assert!(session.home);
        assert!(session.emitted_touch.is_none());

        let session = PointerSession::try_from((session, ClientPoint::new(70.0, 90.0)))
            .expect("fallback touch");
        assert!(!session.home);
        assert_eq!(
            session.emitted_touch.map(|(phase, _)| phase),
            Some(SimulatorTouchPhase::Down)
        );
        let release = PointerRelease::from((session, ClientPoint::new(70.0, 90.0)));
        assert!(matches!(
            release.touch,
            Some(SimulatorTouch {
                phase: SimulatorTouchPhase::Up,
                ..
            })
        ));
    }
}
