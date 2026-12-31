use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::task::Waker;

use bevy_ecs::prelude::{Entity, NonSendMut, Res};
use bevy_ecs::system::SystemParam;
use bevy_winit::{EventLoopProxy, WINIT_WINDOWS, WinitUserEvent};
use tracing::error;
use vmux_ecs::{UiReceiveRaw, UiWireFormat};
use wry::dpi::{LogicalPosition, LogicalSize};

use crate::host::{PageAppearance, PageBounds};
use crate::platform::DirectoryFile;
use crate::{
    Appearance, AssetResponse, Assets, BuiltWebView, Embedding, Instance, LifecycleSink,
    LifecycleUpdate, Outbox, Page, WryWebViewBuilder, WryWebViewState, WryWebViews,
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
        let (sender, receiver) = channel();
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
            position: LogicalPosition::new(bounds.left as f64, bounds.top as f64).into(),
            size: LogicalSize::new(bounds.width.max(1.0) as f64, bounds.height.max(1.0) as f64)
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
    pub(super) runtime: Res<'w, vmux_ecs::AsyncRuntime>,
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
        let waker = mount
            .proxy
            .map(vmux_ecs::WinitWake::from)
            .map(Waker::from)
            .unwrap_or_else(|| Waker::noop().clone());
        let embed = Embedding {
            outbox: Outbox::from(ChannelOutbox {
                page: mount.entity,
                generation: mount.generation,
                page_url,
                sender: self.renderer.sender.clone(),
                waker: waker.clone(),
            }),
            assets: Assets::from(StaticAssets {
                default_css: mount.stylesheet,
                directory: mount.asset_directory,
            }),
            lifecycle: LifecycleSink::from(ChannelLifecycle {
                page: mount.entity,
                generation: mount.generation,
                sender: self.renderer.sender.clone(),
                waker: waker.clone(),
            }),
            waker,
            navigation_revision,
            ipc_epoch,
        };
        let rect = wry::Rect::from(mount.bounds);
        let native_appearance = Appearance::from(mount.appearance);
        let BuiltWebView(webview, state) = WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(mount.window) else {
                return Err("target winit window is not ready".to_string());
            };
            BuiltWebView::try_from((
                WryWebViewBuilder {
                    page: mount.page,
                    bounds: rect,
                    embed,
                    instance: Instance::default(),
                    appearance: native_appearance,
                    interactive: mount.interactive,
                },
                &**window,
                self.runtime.clone(),
                &self.views.context,
            ))
            .map_err(|error| error.to_string())
        })?;
        let _ = webview
            .raw
            .set_visible(true)
            .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
        let revision = u64::from(&webview).max(1);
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

struct StaticAssets {
    default_css: Option<String>,
    directory: Option<PathBuf>,
}

impl StaticAssets {
    const FALLBACK_CSS: &'static str =
        "html,body{margin:0;padding:0;height:100%;font-family:system-ui,-apple-system,sans-serif;}";
    const MAX_STATIC_ASSET_BYTES: u64 = 32 * 1024 * 1024;
}

struct PercentDecoded(Option<String>);

impl From<&str> for PercentDecoded {
    fn from(input: &str) -> Self {
        let bytes = input.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] == b'%' {
                if index + 2 >= bytes.len() {
                    return Self(None);
                }
                let (Some(hi), Some(lo)) = (
                    (bytes[index + 1] as char).to_digit(16),
                    (bytes[index + 2] as char).to_digit(16),
                ) else {
                    return Self(None);
                };
                out.push(((hi << 4) | lo) as u8);
                index += 3;
            } else {
                out.push(bytes[index]);
                index += 1;
            }
        }
        Self(String::from_utf8(out).ok())
    }
}

struct AssetRelativePath(Option<String>);

impl From<&str> for AssetRelativePath {
    fn from(url: &str) -> Self {
        let after_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
        let without_query = after_scheme.split(['?', '#']).next().unwrap_or("");
        let relative = without_query
            .split_once('/')
            .map(|(_, rest)| rest)
            .unwrap_or("")
            .trim_start_matches('/');
        if relative.is_empty() {
            return Self(None);
        }
        let Some(decoded) = PercentDecoded::from(relative).0 else {
            return Self(None);
        };
        let decoded = decoded.trim_start_matches('/');
        if decoded.is_empty() || decoded.contains('\0') {
            return Self(None);
        }
        let path = Path::new(decoded);
        if path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Self(None);
        }
        Self(Some(decoded.to_string()))
    }
}

struct AssetMime(&'static str);

impl From<&Path> for AssetMime {
    fn from(path: &Path) -> Self {
        Self(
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
            },
        )
    }
}

struct ResolvedAsset(Option<(String, Vec<u8>)>);

impl From<(&StaticAssets, &str)> for ResolvedAsset {
    fn from((assets, url): (&StaticAssets, &str)) -> Self {
        let Some(relative) = AssetRelativePath::from(url).0 else {
            return Self(None);
        };
        if relative == "assets/index.css"
            && let Some(css) = &assets.default_css
        {
            return Self(Some((
                "text/css; charset=utf-8".to_string(),
                css.as_bytes().to_vec(),
            )));
        }
        if let Some(directory) = &assets.directory
            && let Some((path, bytes)) = DirectoryFile::from((
                directory.as_path(),
                relative.as_str(),
                StaticAssets::MAX_STATIC_ASSET_BYTES,
            ))
            .0
        {
            return Self(Some((AssetMime::from(path.as_path()).0.to_string(), bytes)));
        }
        if relative == "assets/index.css" {
            return Self(Some((
                "text/css; charset=utf-8".to_string(),
                StaticAssets::FALLBACK_CSS.as_bytes().to_vec(),
            )));
        }
        Self(None)
    }
}

impl From<StaticAssets> for Assets {
    fn from(assets: StaticAssets) -> Self {
        Self(Rc::new(move |url, reply| {
            match ResolvedAsset::from((&assets, url)).0 {
                Some((mime, bytes)) => {
                    let _ = AssetResponse::from((reply, 200, mime.as_str(), bytes));
                }
                None => {
                    let _ = AssetResponse::from((reply, 404, "text/plain", Vec::new()));
                }
            }
        }))
    }
}

struct ChannelLifecycle {
    page: Entity,
    generation: u64,
    sender: Sender<NativeEvent>,
    waker: Waker,
}

impl From<ChannelLifecycle> for LifecycleSink {
    fn from(lifecycle: ChannelLifecycle) -> Self {
        Self(Rc::new(move |update| {
            let _ = lifecycle.sender.send(NativeEvent {
                page: lifecycle.page,
                update: NativeUpdate::Lifecycle {
                    generation: lifecycle.generation,
                    update,
                },
            });
            lifecycle.waker.wake_by_ref();
        }))
    }
}

struct ChannelOutbox {
    page: Entity,
    generation: u64,
    page_url: Arc<Mutex<String>>,
    sender: Sender<NativeEvent>,
    waker: Waker,
}

impl From<ChannelOutbox> for Outbox {
    fn from(outbox: ChannelOutbox) -> Self {
        let send_url = Arc::clone(&outbox.page_url);
        let page = outbox.page;
        let generation = outbox.generation;
        let sender = outbox.sender;
        let waker = outbox.waker;
        let page_url = outbox.page_url;
        Self {
            send: Rc::new(move |id, bytes, navigation_revision, ipc_epoch| {
                let current_url = send_url.lock().map(|url| url.clone()).unwrap_or_default();
                let raw = UiReceiveRaw {
                    page,
                    id: id.to_string(),
                    payload: bytes.to_vec(),
                    format: UiWireFormat::Binary,
                    page_url: current_url,
                    generation,
                    navigation_revision,
                    ipc_epoch,
                };
                if sender
                    .send(NativeEvent {
                        page,
                        update: NativeUpdate::UiEvent(raw),
                    })
                    .is_err()
                {
                    error!("vmux_page: native outbox receiver dropped");
                }
                waker.wake_by_ref();
                Ok(())
            }),
            on_page: Some(Rc::new(move |url| {
                if let Ok(mut current) = page_url.lock() {
                    *current = url.to_string();
                }
            })),
            on_title: None,
            on_favicon: None,
            on_console: None,
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn resolves_custom_stylesheet_directory_assets_and_blocks_traversal() {
        let temp = TempDir::new("vmux-page-assets").unwrap();
        let asset_dir = temp.create_dir("assets").unwrap();
        temp.write_file("assets/app.js", b"console.log(1);")
            .unwrap();
        temp.write_file("assets/my icon.svg", b"<svg/>").unwrap();

        let assets = StaticAssets {
            default_css: Some("body{color:red;}".to_string()),
            directory: Some(temp.path().to_path_buf()),
        };

        let (mime, css) = ResolvedAsset::from((&assets, "app://counter/assets/index.css"))
            .0
            .unwrap();
        assert!(mime.starts_with("text/css"));
        assert_eq!(css, b"body{color:red;}");

        let (js_mime, js) = ResolvedAsset::from((&assets, "app://counter/assets/app.js?v=1"))
            .0
            .unwrap();
        assert!(js_mime.starts_with("application/javascript"));
        assert_eq!(js, b"console.log(1);");

        let (svg_mime, svg) = ResolvedAsset::from((&assets, "app://counter/assets/my%20icon.svg"))
            .0
            .unwrap();
        assert_eq!(svg_mime, "image/svg+xml");
        assert_eq!(svg, b"<svg/>");

        assert!(
            ResolvedAsset::from((&assets, "app://counter/../secret.txt"))
                .0
                .is_none()
        );
        assert!(
            ResolvedAsset::from((&assets, "app://counter/assets/%2e%2e/secret.txt"))
                .0
                .is_none()
        );

        let fallback = StaticAssets {
            default_css: None,
            directory: None,
        };
        assert!(
            ResolvedAsset::from((&fallback, "app://counter/assets/index.css"))
                .0
                .is_some()
        );

        #[cfg(unix)]
        {
            let outside_dir = TempDir::new("vmux-page-outside").unwrap();
            let outside = outside_dir.write_file("outside.txt", b"secret").unwrap();
            let link = asset_dir.join("escape.txt");
            unix_fs::symlink(&outside, &link).unwrap();
            assert!(
                ResolvedAsset::from((&assets, "app://counter/assets/escape.txt"))
                    .0
                    .is_none()
            );

            let fifo = asset_dir.join("pipe.txt");
            let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
            assert!(
                ResolvedAsset::from((&assets, "app://counter/assets/pipe.txt"))
                    .0
                    .is_none()
            );
        }
    }
}
