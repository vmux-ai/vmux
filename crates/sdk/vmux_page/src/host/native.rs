use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::{Entity, NonSendMut, Res};
use bevy_ecs::system::SystemParam;
use bevy_winit::{EventLoopProxy, WINIT_WINDOWS, WinitUserEvent};
use crossbeam_channel::{Receiver, Sender};
use tracing::error;
use vmux_ecs::{UiReceiveRaw, UiWireFormat};
use vmux_ui::hooks::EventListenerError;

use crate::host::{PageAppearance, PageBounds};
use crate::platform::{Host, PagePlatform};
use crate::{
    Appearance, AssetReply, Assets as RendererAssets, Embedding, Instance, LifecycleSink,
    LifecycleUpdate, Outbox as RendererOutbox, Page, Wake as RendererWake, WryWebViewBuilder,
    WryWebViewState, WryWebViews,
};

pub(super) struct NativeEvent {
    pub(super) page: Entity,
    pub(super) update: NativeUpdate,
}

pub(super) enum NativeUpdate {
    UiEvent(UiReceiveRaw),
    Lifecycle {
        generation: u64,
        update: LifecycleUpdate,
    },
}

pub(super) struct MountedPageMeta {
    pub(super) window: Entity,
    pub(super) bounds: PageBounds,
    pub(super) generation: u64,
}

pub(super) struct NativeRenderer {
    pub(super) pages: HashMap<Entity, MountedPageMeta>,
    pub(super) sender: Sender<NativeEvent>,
    pub(super) receiver: Receiver<NativeEvent>,
}

impl Default for NativeRenderer {
    fn default() -> Self {
        let (sender, receiver) = crossbeam_channel::unbounded();
        Self {
            pages: HashMap::new(),
            sender,
            receiver,
        }
    }
}

impl From<PageBounds> for wry::Rect {
    fn from(bounds: PageBounds) -> Self {
        Self {
            position: wry::dpi::LogicalPosition::new(bounds.left as f64, bounds.top as f64).into(),
            size: wry::dpi::LogicalSize::new(
                bounds.width.max(1.0) as f64,
                bounds.height.max(1.0) as f64,
            )
            .into(),
        }
    }
}

impl From<PageAppearance> for Appearance {
    fn from(appearance: PageAppearance) -> Self {
        match appearance {
            PageAppearance::Light => Self::Light,
            PageAppearance::Dark => Self::Dark,
            PageAppearance::System => Self::System,
        }
    }
}

#[derive(SystemParam)]
pub(super) struct NativePages<'w> {
    pub(super) renderer: NonSendMut<'w, NativeRenderer>,
    pub(super) views: NonSendMut<'w, WryWebViews>,
    pub(super) runtime: Res<'w, vmux_task::TokioRuntime>,
}

pub(super) struct NativePageMount {
    pub(super) entity: Entity,
    pub(super) window: Entity,
    pub(super) page: &'static Page,
    pub(super) bounds: PageBounds,
    pub(super) appearance: PageAppearance,
    pub(super) interactive: bool,
    pub(super) generation: u64,
    pub(super) stylesheet: Option<String>,
    pub(super) asset_directory: Option<PathBuf>,
    pub(super) proxy: Option<EventLoopProxy<WinitUserEvent>>,
}

impl NativePages<'_> {
    pub(super) fn mount_page(
        &mut self,
        mount: NativePageMount,
    ) -> Result<(u64, WryWebViewState), String> {
        let page_url = Arc::new(Mutex::new(mount.page.url.to_string()));
        let navigation_revision = Rc::new(Cell::new(1));
        let ipc_epoch = Rc::new(Cell::new(1));
        let waker: Rc<dyn RendererWake> = Rc::new(WinitPageWake { proxy: mount.proxy });
        let embed = Embedding {
            outbox: Rc::new(ChannelOutbox {
                page: mount.entity,
                generation: mount.generation,
                page_url,
                sender: self.renderer.sender.clone(),
                waker: Rc::clone(&waker),
            }),
            assets: Rc::new(StaticAssets {
                default_css: mount.stylesheet,
                directory: mount.asset_directory,
            }),
            waker: Rc::clone(&waker),
            lifecycle: Rc::new(ChannelLifecycle {
                page: mount.entity,
                generation: mount.generation,
                sender: self.renderer.sender.clone(),
                waker,
            }),
            navigation_revision,
            ipc_epoch,
        };
        let rect = wry::Rect::from(mount.bounds);
        let native_appearance = Appearance::from(mount.appearance);
        let (webview, state) = WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(mount.window) else {
                return Err("target winit window is not ready".to_string());
            };
            WryWebViewBuilder {
                page: mount.page,
                bounds: rect,
                embed,
                instance: Instance::default(),
                appearance: native_appearance,
                interactive: mount.interactive,
            }
            .build_with_runtime(&**window, self.runtime.clone(), &self.views.context)
            .map_err(|error| error.to_string())
        })?;
        let _ = webview
            .raw
            .set_visible(true)
            .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
        let revision = webview.navigation_revision().max(1);
        self.views.active.insert(mount.entity, webview);
        self.renderer.pages.insert(
            mount.entity,
            MountedPageMeta {
                window: mount.window,
                bounds: mount.bounds,
                generation: mount.generation,
            },
        );
        Ok((revision, state))
    }

    pub(super) fn unmount_page(&mut self, entity: Entity) -> bool {
        let removed_meta = self.renderer.pages.remove(&entity).is_some();
        if let Some(webview) = self.views.active.remove(&entity) {
            let _ = webview
                .raw
                .set_visible(false)
                .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
            return true;
        }
        removed_meta
    }

    pub(super) fn set_page_bounds(&mut self, entity: Entity, bounds: PageBounds) {
        let Some(mounted) = self.renderer.pages.get_mut(&entity) else {
            return;
        };
        if mounted.bounds == bounds {
            return;
        }
        mounted.bounds = bounds;
        if let Some(webview) = self.views.active.get(&entity) {
            let _ = webview
                .raw
                .set_bounds(wry::Rect::from(bounds))
                .inspect_err(|e| error!("vmux_page: set_bounds failed: {e}"));
        }
    }
}

struct WinitPageWake {
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
}

impl RendererWake for WinitPageWake {
    fn wake(&self) {
        if let Some(proxy) = &self.proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }

    fn task_waker(&self) -> std::task::Waker {
        vmux_runner::WinitWake::optional_waker(self.proxy.clone())
            .unwrap_or_else(|| std::task::Waker::noop().clone())
    }
}

struct StaticAssets {
    default_css: Option<String>,
    directory: Option<PathBuf>,
}

impl StaticAssets {
    const FALLBACK_CSS: &'static str =
        "html,body{margin:0;padding:0;height:100%;font-family:system-ui,-apple-system,sans-serif;}";
    const MAX_STATIC_ASSET_BYTES: u64 = 32 * 1024 * 1024;

    fn resolve(&self, url: &str) -> Option<(String, Vec<u8>)> {
        let relative = Self::extract_path(url)?;
        if relative == "assets/index.css"
            && let Some(css) = &self.default_css
        {
            return Some((
                "text/css; charset=utf-8".to_string(),
                css.as_bytes().to_vec(),
            ));
        }
        if let Some(directory) = &self.directory
            && let Some((path, bytes)) =
                Host::read_directory_file(directory, &relative, Self::MAX_STATIC_ASSET_BYTES)
        {
            return Some((Self::mime_for(&path).to_string(), bytes));
        }
        if relative == "assets/index.css" {
            return Some((
                "text/css; charset=utf-8".to_string(),
                Self::FALLBACK_CSS.as_bytes().to_vec(),
            ));
        }
        None
    }

    fn extract_path(url: &str) -> Option<String> {
        let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
        let without_query = after_scheme.split(['?', '#']).next().unwrap_or("");
        let relative = without_query
            .split_once('/')
            .map(|(_, rest)| rest)
            .unwrap_or("")
            .trim_start_matches('/');
        if relative.is_empty() {
            return None;
        }
        let decoded = Self::percent_decode(relative)?;
        let decoded = decoded.trim_start_matches('/');
        if decoded.is_empty() || decoded.contains('\0') {
            return None;
        }
        let path = Path::new(decoded);
        if path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return None;
        }
        Some(decoded.to_string())
    }

    fn percent_decode(input: &str) -> Option<String> {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return None;
                }
                let hi = (bytes[index + 1] as char).to_digit(16)?;
                let lo = (bytes[index + 2] as char).to_digit(16)?;
                out.push(((hi << 4) | lo) as u8);
                index += 3;
            } else {
                out.push(bytes[index]);
                index += 1;
            }
        }
        String::from_utf8(out).ok()
    }

    fn mime_for(path: &Path) -> &'static str {
        match path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
        {
            "css" => "text/css; charset=utf-8",
            "js" | "mjs" => "application/javascript; charset=utf-8",
            "html" | "htm" => "text/html; charset=utf-8",
            "json" => "application/json; charset=utf-8",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "woff2" => "font/woff2",
            "woff" => "font/woff",
            "ttf" => "font/ttf",
            _ => "application/octet-stream",
        }
    }
}

impl RendererAssets for StaticAssets {
    fn fetch(&self, url: &str, reply: AssetReply) {
        match self.resolve(url) {
            Some((mime, bytes)) => reply.respond(200, &mime, bytes),
            None => reply.respond(404, "text/plain", Vec::new()),
        }
    }
}

struct ChannelOutbox {
    page: Entity,
    generation: u64,
    page_url: Arc<Mutex<String>>,
    sender: Sender<NativeEvent>,
    waker: Rc<dyn RendererWake>,
}

impl RendererOutbox for ChannelOutbox {
    fn send(
        &self,
        id: &str,
        bytes: &[u8],
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> Result<(), EventListenerError> {
        let page_url = self
            .page_url
            .lock()
            .map(|url| url.clone())
            .unwrap_or_default();
        let raw = UiReceiveRaw {
            page: self.page,
            id: id.to_string(),
            payload: bytes.to_vec(),
            format: UiWireFormat::Binary,
            page_url,
            generation: self.generation,
            navigation_revision,
            ipc_epoch,
        };
        if self
            .sender
            .send(NativeEvent {
                page: self.page,
                update: NativeUpdate::UiEvent(raw),
            })
            .is_err()
        {
            error!("vmux_page: native outbox receiver dropped");
        }
        self.waker.wake();
        Ok(())
    }

    fn set_page(&self, url: &str) {
        if let Ok(mut current) = self.page_url.lock() {
            *current = url.to_string();
        }
    }
}

struct ChannelLifecycle {
    page: Entity,
    generation: u64,
    sender: Sender<NativeEvent>,
    waker: Rc<dyn RendererWake>,
}

impl LifecycleSink for ChannelLifecycle {
    fn update(&self, update: LifecycleUpdate) {
        let _ = self.sender.send(NativeEvent {
            page: self.page,
            update: NativeUpdate::Lifecycle {
                generation: self.generation,
                update,
            },
        });
        self.waker.wake();
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn resolves_custom_stylesheet_directory_assets_and_blocks_traversal() {
        let temp = TestTempDir::new("vmux-page-assets").unwrap();
        let asset_dir = temp.create_dir("assets").unwrap();
        temp.write_file("assets/app.js", b"console.log(1);")
            .unwrap();
        temp.write_file("assets/my icon.svg", b"<svg/>").unwrap();

        let assets = StaticAssets {
            default_css: Some("body{color:red;}".to_string()),
            directory: Some(temp.path().to_path_buf()),
        };

        let (mime, css) = assets.resolve("app://counter/assets/index.css").unwrap();
        assert!(mime.starts_with("text/css"));
        assert_eq!(css, b"body{color:red;}");

        let (js_mime, js) = assets.resolve("app://counter/assets/app.js?v=1").unwrap();
        assert!(js_mime.starts_with("application/javascript"));
        assert_eq!(js, b"console.log(1);");

        let (svg_mime, svg) = assets
            .resolve("app://counter/assets/my%20icon.svg")
            .unwrap();
        assert_eq!(svg_mime, "image/svg+xml");
        assert_eq!(svg, b"<svg/>");

        assert!(assets.resolve("app://counter/../secret.txt").is_none());
        assert!(
            assets
                .resolve("app://counter/assets/%2e%2e/secret.txt")
                .is_none()
        );

        let fallback = StaticAssets {
            default_css: None,
            directory: None,
        };
        assert!(fallback.resolve("app://counter/assets/index.css").is_some());

        #[cfg(unix)]
        {
            let outside_dir = TestTempDir::new("vmux-page-outside").unwrap();
            let outside = outside_dir.write_file("outside.txt", b"secret").unwrap();
            let link = asset_dir.join("escape.txt");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(assets.resolve("app://counter/assets/escape.txt").is_none());

            let fifo = asset_dir.join("pipe.txt");
            let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
            assert!(assets.resolve("app://counter/assets/pipe.txt").is_none());
        }
    }
}
