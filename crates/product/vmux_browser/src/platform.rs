use std::process::Command;

#[cfg(not(target_os = "macos"))]
use bevy_app::{App, Plugin};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) use self::NoopPlatformPlugin as HostFocusPlatformPlugin;
#[cfg(not(target_os = "macos"))]
pub(crate) use self::NoopPlatformPlugin as PageBackendPlatformPlugin;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub(crate) use fallback::{FallbackBrowserPlugin as BrowserPlatformPlugin, SUPPORTS_AUTH_MODAL};
#[cfg(target_os = "linux")]
pub(crate) use linux::{
    HostFocusPlatformPlugin, LinuxBrowserPlugin as BrowserPlatformPlugin, SUPPORTS_AUTH_MODAL,
};
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    HostFocusPlatformPlugin, MacosBrowserPlugin as BrowserPlatformPlugin,
    PageBackendPlatformPlugin, SUPPORTS_AUTH_MODAL,
};
#[cfg(target_os = "windows")]
pub(crate) use windows::{
    HostFocusPlatformPlugin, SUPPORTS_AUTH_MODAL, WindowsBrowserPlugin as BrowserPlatformPlugin,
};

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod linux_codec;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", test))]
mod win32_codec;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(target_os = "macos"))]
pub(crate) struct NoopPlatformPlugin;

#[cfg(not(target_os = "macos"))]
impl Plugin for NoopPlatformPlugin {
    fn build(&self, _app: &mut App) {}
}

#[derive(Clone, Copy)]
pub(crate) struct ConfiguredCefPlugin(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct WindowedViewWindowMatch(pub(crate) bool);

pub(crate) struct ExternalOpenCommand(pub(crate) Command);
