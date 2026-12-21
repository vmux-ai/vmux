use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::process::Command;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::core::prelude::NativeMouseButtons;
use bevy_cef::prelude::{Browsers, CefPlugin, PointerButton};
use objc2_app_kit::{NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_ecs::PageOpenSet;
use vmux_page::{WryWebViewPlugin, WryWebViewSet};

use crate::host::NATIVE_COMMAND_BAR_ROUTE;
use crate::native_focus::NativeFocusPlugin;
use crate::page_backend::wkwebview::WkWebViewPageBackendPlugin;
use crate::page_discovery::{PageDiscoveryPlugin, PageDiscoverySet};
use crate::page_lifecycle::{PageLifecyclePlugin, PageLifecycleSet};
use crate::page_mailbox::{
    PageConsoleMailbox, PageConsoleReceiver, PageConsoleSender, PageLifecycleMailbox,
    PageLifecycleReceiver, PageLifecycleSender, PageMetadataMailbox, PageMetadataReceiver,
    PageMetadataSender,
};
use crate::platform::{BrowserPlatform, CommandBarPointerEvent};
use crate::present::WindowedFrameRect;
use embedder::PageWaker;
use host_focus::HostFocusPlatformPlugin;
use presentation::SurfacePresentationPlugin;
use renderer::PageRendererPlugin;
use surface_open::SurfaceOpenPlugin;

mod embedder;
mod host_focus;
mod presentation;
mod renderer;
mod simulator_frame;
mod surface_open;
mod surface_state;

#[cfg(test)]
mod tests;

static BRIDGE: LazyLock<Mutex<NativeBridgeState>> = LazyLock::new(Default::default);

#[derive(Default)]
struct NativeBridgeState {
    frames: Vec<WindowedFrameRect>,
    pointer_events: Vec<CommandBarPointerEvent>,
}

pub(crate) struct Host;

impl Host {
    fn frame_contains(frame: WindowedFrameRect, point: Vec2) -> bool {
        point.x >= frame.left
            && point.x <= frame.right()
            && point.y >= frame.top
            && point.y <= frame.bottom()
    }

    fn frames_union(frames: &[WindowedFrameRect]) -> Option<WindowedFrameRect> {
        let first = *frames.first()?;
        let mut left = first.left;
        let mut top = first.top;
        let mut right = first.right();
        let mut bottom = first.bottom();
        for frame in &frames[1..] {
            left = left.min(frame.left);
            top = top.min(frame.top);
            right = right.max(frame.right());
            bottom = bottom.max(frame.bottom());
        }
        Some(WindowedFrameRect {
            left,
            top,
            width: right - left,
            height: bottom - top,
        })
    }

    fn command_bar_local_position(x_px: f32, y_px: f32) -> Option<Vec2> {
        let route = *NATIVE_COMMAND_BAR_ROUTE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !route.owns_input {
            return None;
        }
        let frame = route.frame?;
        if x_px < frame.left_px
            || x_px > frame.left_px + frame.width_px
            || y_px < frame.top_px
            || y_px > frame.top_px + frame.height_px
        {
            return None;
        }
        let scale = route.scale.max(1.0e-6);
        Some(Vec2::new(
            (x_px - frame.left_px) / scale,
            (y_px - frame.top_px) / scale,
        ))
    }

    fn os_crypt_key() -> Result<bevy_cef::CefOsCryptKey, String> {
        let key = vmux_ecs::profile::safe_storage::SafeStorage::browser_key()
            .map_err(|error| error.to_string())?;
        Ok(bevy_cef::CefOsCryptKey::new(*key.as_bytes()))
    }
}

pub(super) trait MacosTransport {
    fn fetch_loopback_http(
        port: u16,
        request: &str,
        connect_timeout: Duration,
        read_timeout: Duration,
        write_timeout: Duration,
        max_bytes: u64,
    ) -> Result<Vec<u8>, String>;
}

impl MacosTransport for Host {
    fn fetch_loopback_http(
        port: u16,
        request: &str,
        connect_timeout: Duration,
        read_timeout: Duration,
        write_timeout: Duration,
        max_bytes: u64,
    ) -> Result<Vec<u8>, String> {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        let mut socket = TcpStream::connect_timeout(&address.into(), connect_timeout)
            .map_err(|error| format!("simulator frame connection failed: {error}"))?;
        socket
            .set_nodelay(true)
            .map_err(|error| format!("simulator frame socket setup failed: {error}"))?;
        socket
            .set_read_timeout(Some(read_timeout))
            .map_err(|error| format!("simulator frame read timeout setup failed: {error}"))?;
        socket
            .set_write_timeout(Some(write_timeout))
            .map_err(|error| format!("simulator frame write timeout setup failed: {error}"))?;
        socket
            .write_all(request.as_bytes())
            .map_err(|error| format!("simulator frame request failed: {error}"))?;
        let mut response = Vec::new();
        socket
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut response)
            .map_err(|error| format!("simulator frame response failed: {error}"))?;
        if response.len() as u64 > max_bytes {
            return Err("simulator frame response exceeds size limit".to_string());
        }
        Ok(response)
    }
}

impl BrowserPlatform for Host {
    fn configure_cef_plugin(mut plugin: CefPlugin) -> CefPlugin {
        plugin.os_crypt_key_provider = Some(Self::os_crypt_key);
        plugin
    }

    fn install_host_focus(app: &mut App) {
        app.add_plugins(HostFocusPlatformPlugin);
    }

    fn install_page_backend(app: &mut App) {
        app.add_plugins(WkWebViewPageBackendPlugin);
    }

    fn windowed_view_matches_window(browsers: &Browsers, owner: Entity, host: Entity) -> bool {
        WINIT_WINDOWS.with_borrow(|windows| {
            let Some(window) = windows.get_window(host) else {
                return false;
            };
            let Ok(handle) = window.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
                return false;
            };
            let view: &NSView = unsafe { &*handle.ns_view.as_ptr().cast() };
            let Some(window) = view.window() else {
                return false;
            };
            let identity = (&*window as *const NSWindow) as isize;
            browsers.windowed_view_matches_window(&owner, identity)
        })
    }

    fn supports_auth_modal() -> bool {
        true
    }

    fn external_open_command(url: &str) -> Command {
        let mut cmd = Command::new("open");
        cmd.arg(url);
        cmd
    }

    fn windowed_page_changed(previous: Vec2, current: Vec2) -> bool {
        let bridge = BRIDGE.lock().unwrap_or_else(|error| error.into_inner());
        let previous = bridge
            .frames
            .iter()
            .position(|frame| Self::frame_contains(*frame, previous));
        let current = bridge
            .frames
            .iter()
            .position(|frame| Self::frame_contains(*frame, current));
        previous != current
    }

    fn windowed_page_edge_contains(point: Vec2, margin: f32) -> bool {
        let bridge = BRIDGE.lock().unwrap_or_else(|error| error.into_inner());
        for frame in &bridge.frames {
            if !Self::frame_contains(*frame, point) {
                continue;
            }
            let distance = (point.x - frame.left)
                .min(frame.right() - point.x)
                .min(point.y - frame.top)
                .min(frame.bottom() - point.y);
            if distance <= margin {
                return true;
            }
        }
        false
    }

    fn windowed_page_contains_point(x_px: f32, y_px: f32) -> bool {
        let point = Vec2::new(x_px, y_px);
        BRIDGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .frames
            .iter()
            .copied()
            .any(|frame| Self::frame_contains(frame, point))
    }

    fn command_bar_contains_point(x_px: f32, y_px: f32) -> bool {
        Self::command_bar_local_position(x_px, y_px).is_some()
    }

    fn set_windowed_page_frames(mut frames: Vec<WindowedFrameRect>) -> Vec<WindowedFrameRect> {
        let mut bridge = BRIDGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::swap(&mut bridge.frames, &mut frames);
        frames.clear();
        frames
    }

    fn windowed_page_bounds() -> Option<WindowedFrameRect> {
        let bridge = BRIDGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self::frames_union(&bridge.frames)
    }

    fn drain_command_bar_pointer_events() -> Vec<CommandBarPointerEvent> {
        std::mem::take(
            &mut BRIDGE
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pointer_events,
        )
    }

    fn queue_command_bar_pointer_move(x_px: f32, y_px: f32, buttons: NativeMouseButtons) -> bool {
        let Some(position) = Self::command_bar_local_position(x_px, y_px) else {
            return false;
        };
        BRIDGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pointer_events
            .push(CommandBarPointerEvent::Move { position, buttons });
        true
    }

    fn queue_command_bar_pointer_button(x_px: f32, y_px: f32, button: u8, released: bool) -> bool {
        let Some(position) = Self::command_bar_local_position(x_px, y_px) else {
            return false;
        };
        let button = match button {
            1 => PointerButton::Secondary,
            2 => PointerButton::Middle,
            _ => PointerButton::Primary,
        };
        BRIDGE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pointer_events
            .push(CommandBarPointerEvent::Button {
                position,
                button,
                released,
            });
        true
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum MacosUpdateSet {
    Retire,
    Open,
    Appearance,
}

pub(crate) struct MacosBrowserPlugin;

impl Plugin for MacosBrowserPlugin {
    fn build(&self, app: &mut App) {
        let metadata = PageMetadataMailbox::default();
        let lifecycle = PageLifecycleMailbox::default();
        let console = PageConsoleMailbox::default();
        let startup = Mutex::new(Some((metadata, lifecycle, console)));
        app.configure_sets(
            PostUpdate,
            WryWebViewSet::Sync.before(vmux_ecs::UiStateFlushSet),
        )
        .configure_sets(
            PostUpdate,
            vmux_ecs::UiStateFlushSet
                .after(vmux_flex::prelude::LayoutSystems::Layout)
                .after(crate::BrowserSystemSet::SyncWindowedFrames),
        )
        .configure_sets(
            PostUpdate,
            crate::BrowserSystemSet::HostFocusApplied.after(presentation::NativeFinalizeSet),
        )
        .configure_sets(
            Update,
            (
                PageDiscoverySet,
                MacosUpdateSet::Retire,
                MacosUpdateSet::Open,
                PageLifecycleSet::Interaction,
                PageLifecycleSet::Apply,
                PageLifecycleSet::Metadata,
                PageLifecycleSet::Dropdowns,
                PageLifecycleSet::Paint,
                MacosUpdateSet::Appearance,
            )
                .chain()
                .after(PageOpenSet::HandleKnownPages),
        )
        .add_message::<vmux_layout::presentation::NativeSurfaceReused>()
        .add_message::<vmux_ecs::overlay::PopupDismissRequest>()
        .add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
        .add_plugins((
            WryWebViewPlugin,
            NativeFocusPlugin,
            SurfacePresentationPlugin,
            PageLifecyclePlugin,
            PageDiscoveryPlugin,
            SurfaceOpenPlugin,
            PageRendererPlugin,
        ))
        .add_systems(Startup, move |mut commands: Commands| {
            let (metadata, lifecycle, console) = startup
                .lock()
                .unwrap()
                .take()
                .expect("page metadata runtime can only start once");
            commands.spawn((
                Name::new("Page metadata"),
                PageMetadataSender(metadata.clone()),
                PageMetadataReceiver(metadata),
                PageLifecycleSender(lifecycle.clone()),
                PageLifecycleReceiver(lifecycle),
                PageConsoleSender(console.clone()),
                PageConsoleReceiver(console),
            ));
        })
        .add_systems(First, accept_wakes);
    }
}

fn accept_wakes(_: bevy::ecs::system::NonSendMarker) {
    PageWaker::accept_wakes();
}
