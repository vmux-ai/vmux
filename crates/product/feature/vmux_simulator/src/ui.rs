#![allow(non_snake_case)]

use crate::event::{
    HardwareButton, SimulatorClipboardCopyRequest, SimulatorClipboardCutRequest,
    SimulatorClipboardPasteRequest, SimulatorClipboardSelectAllRequest,
    SimulatorInputHardwareButtonRequest, SimulatorInputKeyRequest,
    SimulatorInputModifiedKeyRequest, SimulatorInputTextRequest, SimulatorKeyModifiers,
    SimulatorTouch, SimulatorTouchPhase, SimulatorUiState,
};
use crate::url::SimulatorRoute;
use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use keyboard::{BrowserCode, BrowserKey};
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

impl CanvasStream {
    fn new(port: u16, capability: String, width: u32, height: u32) -> Self {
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

    fn start_script(&self) -> String {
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
            canvas_id = self.canvas_id,
            loader_id = self.loader_id,
            device_label_id = self.device_label_id,
            port = self.port,
            capability = self.capability,
            width = self.width,
            height = self.height,
        )
    }

    fn stop_script(&self) -> String {
        format!(
            r#"
const streams = globalThis.__vmuxSimulatorStreams;
const controller = streams?.get("{}");
controller?.abort();
streams?.delete("{}");
"#,
            self.canvas_id, self.canvas_id,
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

impl SimulatorKeyEvent {
    fn is_software_keyboard_shortcut(&self) -> bool {
        self.modifiers.meta()
            && !self.modifiers.ctrl()
            && !self.modifiers.alt()
            && !self.modifiers.shift()
            && self.key.eq_ignore_ascii_case("k")
    }

    fn send_clipboard(&self) -> bool {
        if !self.modifiers.meta()
            || self.modifiers.ctrl()
            || self.modifiers.alt()
            || self.modifiers.shift()
        {
            return false;
        }
        match self.key.to_ascii_lowercase().as_str() {
            "a" => {
                let _ = send(&SimulatorClipboardSelectAllRequest);
            }
            "c" => {
                let _ = send(&SimulatorClipboardCopyRequest);
            }
            "x" => {
                let _ = send(&SimulatorClipboardCutRequest);
            }
            "v" => {
                let _ = send(&SimulatorClipboardPasteRequest);
            }
            _ => return false,
        }
        true
    }

    fn send_keystroke(&self) -> bool {
        if self.modifiers.meta()
            && !self.modifiers.ctrl()
            && !self.modifiers.alt()
            && !self.modifiers.shift()
        {
            let button = match self.key.to_ascii_lowercase().as_str() {
                "h" => Some(HardwareButton::Home),
                "l" => Some(HardwareButton::Lock),
                "s" => Some(HardwareButton::Siri),
                _ => None,
            };
            if let Some(button) = button {
                let _ = send(&SimulatorInputHardwareButtonRequest { button });
                return true;
            }
        }
        let modifiers = SimulatorKeyModifiers {
            control: self.modifiers.ctrl(),
            shift: self.modifiers.shift(),
            alt: self.modifiers.alt(),
            meta: self.modifiers.meta(),
        };
        if !modifiers.is_empty() {
            let Some(code) = BrowserCode::new(self.code.clone()).hid_code() else {
                return false;
            };
            let _ = send(&SimulatorInputModifiedKeyRequest { code, modifiers });
            return true;
        }
        let browser_key = BrowserKey::new(self.key.clone());
        if let Some(code) = browser_key.hid_code() {
            let _ = send(&SimulatorInputKeyRequest { code });
            return true;
        }
        let Some(text) = browser_key.text() else {
            return false;
        };
        let _ = send(&SimulatorInputTextRequest { text });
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
}

impl PointerSession {
    const HOME_ACTIVATION_DISTANCE: f32 = 0.03;
    const HOME_COMPLETION_DISTANCE: f32 = 0.08;
    const HOME_START_Y: f32 = 0.88;

    fn start(
        event: &Event<PointerData>,
        size: (f64, f64),
    ) -> Option<(Self, Option<SimulatorTouch>)> {
        let client = event.client_coordinates();
        let local = event.element_coordinates();
        let origin = (client.x - local.x, client.y - local.y);
        let point = Self::fraction((client.x, client.y), origin, size)?;
        let home_candidate = point.1 >= Self::HOME_START_Y;
        let session = Self {
            origin,
            size,
            start: point,
            last: point,
            home_candidate,
            home: false,
            touch_started: !home_candidate,
        };
        let touch = session
            .touch_started
            .then(|| session.touch(SimulatorTouchPhase::Down));
        Some((session, touch))
    }

    fn move_to(mut self, point: ClientPoint) -> Option<(Self, Option<SimulatorTouch>)> {
        let point = Self::fraction((point.x, point.y), self.origin, self.size)?;
        if point == self.last {
            return None;
        }
        self.last = point;
        if !self.home && self.activates_home() {
            self.home = true;
            return Some((self, None));
        }
        if self.home_candidate && self.rejects_home() {
            self.home_candidate = false;
            self.home = false;
            self.touch_started = true;
            return Some((
                self,
                Some(Self::touch_at(self.start, SimulatorTouchPhase::Down)),
            ));
        }
        let touch = self
            .touch_started
            .then(|| self.touch(SimulatorTouchPhase::Move));
        Some((self, touch))
    }

    fn release_at(mut self, point: ClientPoint) -> PointerRelease {
        if let Some(point) = Self::fraction((point.x, point.y), self.origin, self.size) {
            self.last = point;
        }
        if !self.home {
            if !self.touch_started {
                return PointerRelease::touch(Self::touch_at(self.start, SimulatorTouchPhase::Tap));
            }
            return PointerRelease::touch(self.touch(SimulatorTouchPhase::Up));
        }
        if self.completes_home() {
            PointerRelease::home()
        } else {
            PointerRelease::none()
        }
    }

    fn cancel(self) -> PointerRelease {
        if self.home || !self.touch_started {
            PointerRelease::none()
        } else {
            PointerRelease::touch(self.touch(SimulatorTouchPhase::Cancel))
        }
    }

    fn touch(self, phase: SimulatorTouchPhase) -> SimulatorTouch {
        Self::touch_at(self.last, phase)
    }

    fn touch_at(point: (f32, f32), phase: SimulatorTouchPhase) -> SimulatorTouch {
        SimulatorTouch {
            phase,
            x: point.0,
            y: point.1,
        }
    }

    fn is_home(self) -> bool {
        self.home
    }

    fn home_progress(self) -> f32 {
        if !self.home {
            return 0.0;
        }
        ((self.start.1 - self.last.1) / 0.35).clamp(0.0, 1.0)
    }

    fn completes_home(self) -> bool {
        let dx = self.last.0 - self.start.0;
        let dy = self.last.1 - self.start.1;
        dy < -Self::HOME_COMPLETION_DISTANCE && dy.abs() > dx.abs()
    }

    fn activates_home(self) -> bool {
        if !self.home_candidate {
            return false;
        }
        let dx = self.last.0 - self.start.0;
        let dy = self.last.1 - self.start.1;
        dy < -Self::HOME_ACTIVATION_DISTANCE && dy.abs() > dx.abs()
    }

    fn rejects_home(self) -> bool {
        if !self.home_candidate {
            return false;
        }
        let dx = self.last.0 - self.start.0;
        let dy = self.last.1 - self.start.1;
        let distance = (dx.powi(2) + dy.powi(2)).sqrt();
        distance >= Self::HOME_ACTIVATION_DISTANCE && (dy >= 0.0 || dx.abs() >= dy.abs())
    }

    fn fraction(point: (f64, f64), origin: (f64, f64), size: (f64, f64)) -> Option<(f32, f32)> {
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return None;
        }
        Some((
            ((point.0 - origin.0) / size.0).clamp(0.0, 1.0) as f32,
            ((point.1 - origin.1) / size.1).clamp(0.0, 1.0) as f32,
        ))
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
        };
        let (session, touch) = session
            .move_to(ClientPoint::new(50.0, 90.0))
            .expect("home activation");
        assert!(session.home);
        assert!(touch.is_none());

        let (session, touch) = session
            .move_to(ClientPoint::new(70.0, 90.0))
            .expect("fallback touch");
        assert!(!session.home);
        assert_eq!(
            touch.map(|touch| touch.phase),
            Some(SimulatorTouchPhase::Down)
        );
        let release = session.release_at(ClientPoint::new(70.0, 90.0));
        assert!(matches!(
            release.touch,
            Some(SimulatorTouch {
                phase: SimulatorTouchPhase::Up,
                ..
            })
        ));
    }
}
