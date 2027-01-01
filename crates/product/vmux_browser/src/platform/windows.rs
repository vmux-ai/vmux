use std::env;
use std::ffi::c_void;
use std::process::Command;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, CefPlugin, has_browser, is_windowed};

pub(crate) use host_focus::HostFocusPlatformPlugin;

use super::win32_codec::{WindowsCefEnvironment, WindowsCefSwitches, WindowsPresentationPolicy};
use super::{ConfiguredCefPlugin, ExternalOpenCommand, WindowedViewWindowMatch};

mod host_focus;
mod presentation;

const SM_REMOTESESSION: i32 = 0x1000;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Win32Point {
    pub(super) x: i32,
    pub(super) y: i32,
}

#[link(name = "user32")]
unsafe extern "system" {
    pub(super) fn GetActiveWindow() -> *mut c_void;
    pub(super) fn GetForegroundWindow() -> *mut c_void;
    pub(super) fn GetFocus() -> *mut c_void;
    pub(super) fn SetFocus(hwnd: *mut c_void) -> *mut c_void;
    pub(super) fn IsWindow(hwnd: *mut c_void) -> i32;
    pub(super) fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
    pub(super) fn ScreenToClient(hwnd: *mut c_void, point: *mut Win32Point) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    pub(super) fn SystemParametersInfoW(
        ui_action: u32,
        ui_param: u32,
        pv_param: *mut c_void,
        f_win_ini: u32,
    ) -> i32;
}

pub(super) struct Win32EnvProbe;

impl From<Win32EnvProbe> for WindowsCefEnvironment {
    fn from(_probe: Win32EnvProbe) -> Self {
        let mut disable_gpu_sandbox = true;
        let mut force_software_osr = false;
        let mut headless = false;
        for (key, value) in env::vars() {
            match key.as_str() {
                "VMUX_CEF_DISABLE_GPU_SANDBOX" => {
                    disable_gpu_sandbox = !matches!(value.trim(), "0" | "false" | "FALSE");
                }
                "VMUX_CEF_SOFTWARE_OSR" => {
                    force_software_osr = matches!(value.trim(), "1" | "true" | "TRUE");
                }
                "VMUX_HEADLESS" => {
                    headless = matches!(value.trim(), "1" | "true" | "TRUE");
                }
                _ => {}
            }
        }
        let remote_desktop = unsafe { GetSystemMetrics(SM_REMOTESESSION) != 0 };
        Self {
            disable_gpu_sandbox,
            force_software_osr,
            remote_desktop,
            headless,
            d3d11_shared_texture_supported: !remote_desktop && !headless,
        }
    }
}

pub(crate) const SUPPORTS_AUTH_MODAL: bool = false;

impl From<&mut CefPlugin> for ConfiguredCefPlugin {
    fn from(plugin: &mut CefPlugin) -> Self {
        let env = WindowsCefEnvironment::from(Win32EnvProbe);
        let policy = WindowsPresentationPolicy::from(&env);
        let additions = WindowsCefSwitches::from(policy);
        for switch in additions.switches {
            if !plugin.command_line_config.switches.contains(&switch) {
                plugin.command_line_config.switches.push(switch);
            }
        }
        for (key, value) in additions.switch_values {
            if !plugin
                .command_line_config
                .switch_values
                .iter()
                .any(|(existing, _)| *existing == key)
            {
                plugin.command_line_config.switch_values.push((key, value));
            }
        }
        Self(())
    }
}

impl From<(&Browsers, Entity, Entity)> for WindowedViewWindowMatch {
    fn from((browsers, owner, _host): (&Browsers, Entity, Entity)) -> Self {
        if !has_browser(&browsers, owner) || is_windowed(&browsers, &owner) != Some(true) {
            return Self(false);
        }
        let host_hwnd = unsafe { GetActiveWindow() };
        Self(host_hwnd.is_null() || unsafe { IsWindow(host_hwnd) != 0 })
    }
}

impl From<&str> for ExternalOpenCommand {
    fn from(url: &str) -> Self {
        let mut cmd = Command::new("rundll32.exe");
        cmd.args(["url.dll,FileProtocolHandler", url]);
        Self(cmd)
    }
}

pub(crate) struct WindowsBrowserPlugin;

impl Plugin for WindowsBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(presentation::PresentationPlatformPlugin);
    }
}
