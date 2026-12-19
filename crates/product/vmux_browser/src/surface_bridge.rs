use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::Browsers;

#[cfg(any(target_os = "macos", test))]
const NATIVE_DOM_SNAPSHOT_JS: &str = include_str!("native_dom_snapshot.js");

#[derive(SystemParam)]
pub(crate) struct BrowserSurface<'w, 's> {
    cef: NonSend<'w, Browsers>,
    #[cfg(target_os = "macos")]
    native: Option<NonSend<'w, crate::driver::macos::renderer::PageRenderer>>,
    #[cfg(target_os = "macos")]
    snapshot_sender: Option<Res<'w, bevy_cef::prelude::SnapshotResultSender>>,
    #[cfg(target_os = "macos")]
    proxy: Option<Res<'w, bevy::winit::EventLoopProxyWrapper>>,
    metadata: Query<
        'w,
        's,
        (
            Option<&'static vmux_ecs::PageMetadata>,
            Option<&'static ChildOf>,
        ),
    >,
    stack_metadata: Query<'w, 's, &'static vmux_ecs::PageMetadata>,
}

impl BrowserSurface<'_, '_> {
    pub(crate) fn request_snapshot(&self, webview: Entity, request_id: &str) -> bool {
        if self.cef.request_snapshot(&webview, request_id) {
            return true;
        }
        #[cfg(target_os = "macos")]
        {
            self.request_macos_snapshot(webview, request_id)
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub(crate) fn execute_js(&self, webview: Entity, script: &str) -> bool {
        if self.cef.has_browser(webview) {
            self.cef.execute_js(&webview, script);
            return true;
        }
        #[cfg(target_os = "macos")]
        {
            self.native
                .as_deref()
                .and_then(|renderer| renderer.active.get(&webview))
                .is_some_and(|surface| surface.evaluate_script(script))
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub(crate) fn page_metadata(&self, webview: Entity) -> Option<&vmux_ecs::PageMetadata> {
        let (own, parent) = self.metadata.get(webview).ok()?;
        own.or_else(|| self.stack_metadata.get(parent?.parent()).ok())
    }

    pub(crate) fn native_vmux_metadata(&self, webview: Entity) -> Option<&vmux_ecs::PageMetadata> {
        self.page_metadata(webview)
            .filter(|meta| vmux_api::VmuxRoute::parse(&meta.url).is_some())
    }

    #[cfg(target_os = "macos")]
    fn request_macos_snapshot(&self, webview: Entity, request_id: &str) -> bool {
        let Some(surface) = self
            .native
            .as_deref()
            .and_then(|renderer| renderer.active.get(&webview))
        else {
            return false;
        };
        let Some(sender) = self
            .snapshot_sender
            .as_deref()
            .map(|sender| sender.0.clone())
        else {
            return false;
        };
        let metadata = self.page_metadata(webview);
        let fallback_url = metadata.map(|meta| meta.url.clone());
        let fallback_title = metadata.map(|meta| meta.title.clone());
        let owned_id = request_id.to_string();
        let proxy = self.proxy.as_deref().map(|proxy| (**proxy).clone());
        surface.evaluate_script_with_callback(NATIVE_DOM_SNAPSHOT_JS, move |raw| {
            let json = normalize_native_snapshot_json(
                raw,
                fallback_url.as_deref(),
                fallback_title.as_deref(),
            );
            let _ = sender.try_send(bevy_cef::core::prelude::SnapshotResultRaw {
                webview,
                request_id: owned_id.clone(),
                json,
            });
            if let Some(proxy) = &proxy {
                let _ = proxy.send_event(bevy::winit::WinitUserEvent::WakeUp);
            }
        })
    }
}

#[cfg(any(target_os = "macos", test))]
fn unwrap_eval_json(raw: String) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('"')
        && let Ok(unquoted) = serde_json::from_str::<String>(trimmed)
    {
        return unquoted;
    }
    raw
}

#[cfg(any(target_os = "macos", test))]
fn normalize_native_snapshot_json(
    raw: String,
    fallback_url: Option<&str>,
    fallback_title: Option<&str>,
) -> String {
    let unwrapped = unwrap_eval_json(raw);
    let Ok(mut snapshot) = serde_json::from_str::<crate::dom_snapshot::RawSnapshot>(&unwrapped)
    else {
        return unwrapped;
    };
    if let Some(url) = fallback_url.filter(|value| !value.trim().is_empty()) {
        snapshot.url = url.to_string();
    }
    if let Some(title) = fallback_title.filter(|value| !value.trim().is_empty()) {
        snapshot.title = title.to_string();
    }
    serde_json::to_string(&snapshot).unwrap_or(unwrapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom_snapshot::{RawSnapshot, Snapshot};
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn normalizes_json_quoted_wry_eval_output_and_preserves_canonical_page_metadata() {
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
        let wry_quoted = serde_json::to_string(&inner).unwrap();

        let normalized = normalize_native_snapshot_json(
            wry_quoted,
            Some("vmux://sessions/claude/abc"),
            Some("Fix login bug"),
        );
        let parsed: RawSnapshot = serde_json::from_str(&normalized).unwrap();
        let snapshot = Snapshot::from(parsed);

        assert_eq!(snapshot.url, "vmux://sessions/claude/abc");
        assert_eq!(snapshot.title, "Fix login bug");
        assert_eq!(snapshot.nodes.len(), 1);
        assert_eq!(snapshot.nodes[0].role, "button");
        assert_eq!(snapshot.nodes[0].name, "New Session");
        assert!(snapshot.nodes[0].in_viewport);
    }

    #[test]
    fn preserves_document_title_when_page_metadata_title_is_empty() {
        let raw = serde_json::json!({
            "url": "vmux://projects/",
            "title": "Projects",
            "nodes": []
        })
        .to_string();

        let normalized = normalize_native_snapshot_json(raw, Some("vmux://projects/"), Some(""));
        let parsed: RawSnapshot = serde_json::from_str(&normalized).unwrap();
        assert_eq!(parsed.url, "vmux://projects/");
        assert_eq!(parsed.title, "Projects");
    }

    #[test]
    fn invalid_or_empty_eval_result_stays_parse_error_instead_of_faking_empty_page() {
        let normalized =
            normalize_native_snapshot_json(String::new(), Some("vmux://projects/"), Some("P"));
        assert!(serde_json::from_str::<RawSnapshot>(&normalized).is_err());
    }

    #[test]
    fn native_dom_snapshot_script_extracts_dom_bounds_redacts_passwords_and_walks_display_contents()
    {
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

globalThis.window = {
  innerWidth: 1200,
  innerHeight: 800,
  scrollX: 0,
  scrollY: 40,
};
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
        rect: { left: 0, top: 0, width: 0, height: 0 },
        children: [
          el('h1', { text: 'Workspace Settings', rect: { left: 20, top: 16, width: 300, height: 32 } }),
          el('button', {
            text: 'Save',
            disabled: true,
            attrs: { 'aria-label': 'Save changes' },
            rect: { left: 20, top: 64, width: 96, height: 32 },
          }),
          el('input', {
            value: 'super-secret',
            attrs: { type: 'password', placeholder: 'API token' },
            rect: { left: 20, top: 112, width: 240, height: 32 },
          }),
          el('input', {
            checked: true,
            attrs: { type: 'checkbox', 'aria-label': 'Auto reject' },
            rect: { left: 20, top: 160, width: 16, height: 16 },
          }),
          el('input', {
            checked: false,
            attrs: { type: 'checkbox', checked: '', 'aria-label': 'Unchecked box' },
            rect: { left: 20, top: 190, width: 16, height: 16 },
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
        let raw_wry_output = String::from_utf8(output.stdout).unwrap();
        let normalized =
            normalize_native_snapshot_json(raw_wry_output, Some("vmux://settings/"), None);
        let raw: RawSnapshot = serde_json::from_str(&normalized).unwrap();
        let snapshot = Snapshot::from(raw);

        assert_eq!(snapshot.url, "vmux://settings/");
        assert_eq!(snapshot.title, "Settings");
        let viewport = snapshot.viewport.expect("viewport");
        assert_eq!(viewport.width, 1200);
        assert_eq!(viewport.height, 800);
        assert_eq!(viewport.scroll_y, 40);
        assert_eq!(viewport.page_height, 1600);

        assert_eq!(snapshot.nodes.len(), 5);
        assert_eq!(snapshot.nodes[0].role, "heading");
        assert_eq!(snapshot.nodes[0].name, "Workspace Settings");
        assert_eq!(snapshot.nodes[1].role, "button");
        assert_eq!(snapshot.nodes[1].name, "Save changes");
        assert!(snapshot.nodes[1].state.contains(&"disabled".to_string()));
        assert_eq!(snapshot.nodes[2].role, "textbox");
        assert_eq!(snapshot.nodes[2].name, "API token");
        assert_eq!(snapshot.nodes[2].value, None);
        assert_eq!(snapshot.nodes[3].role, "checkbox");
        assert!(snapshot.nodes[3].state.contains(&"checked".to_string()));
        assert_eq!(snapshot.nodes[4].role, "checkbox");
        assert!(!snapshot.nodes[4].state.contains(&"checked".to_string()));
    }
}
