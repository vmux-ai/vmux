use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::process::Command;
use std::sync::Mutex;
use std::time::Duration;

use bevy::prelude::*;
use bevy::winit::WINIT_WINDOWS;
use bevy_cef::prelude::{Browsers, CefPlugin};
use objc2_app_kit::{NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_ecs::PageOpenSet;
use vmux_page::{WryWebViewPlugin, WryWebViewSet};

use crate::native_focus::NativeFocusPlugin;
use crate::page_backend::wkwebview::WkWebViewPageBackendPlugin;
use crate::page_discovery::{PageDiscoveryPlugin, PageDiscoverySet};
use crate::page_lifecycle::{PageLifecyclePlugin, PageLifecycleSet};
use crate::page_mailbox::{
    PageConsoleMailbox, PageConsoleReceiver, PageConsoleSender, PageLifecycleMailbox,
    PageLifecycleReceiver, PageLifecycleSender, PageMetadataMailbox, PageMetadataReceiver,
    PageMetadataSender,
};
use crate::platform::BrowserPlatform;
use host_focus::HostFocusPlatformPlugin;
use presentation::SurfacePresentationPlugin;
use renderer::PageRendererPlugin;
use simulator_frame::SimulatorFramePool;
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

pub(crate) struct Host;

impl Host {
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
        app.init_resource::<SimulatorFramePool>()
            .configure_sets(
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
            });
    }
}
