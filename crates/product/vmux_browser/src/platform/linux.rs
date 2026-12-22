use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;

use bevy::prelude::*;
use bevy_cef::prelude::{Browsers, CefPlugin};

use crate::linux_codec::{
    LinuxCefEnvironment, LinuxCefSwitches, LinuxPasswordStoreProbe, LinuxPresentationPolicy,
    LinuxSandboxProbe, LinuxSysctlBool,
};
use crate::platform::BrowserPlatform;

mod host_focus;
mod wake;

const SETUID_BIT: u32 = 0o4000;
const O_NONBLOCK: i32 = 0o4000;
#[cfg(any(target_arch = "aarch64", target_arch = "arm"))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(not(any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o400_000;
const MAX_SYSCTL_BYTES: u64 = 256;

struct BoundedSysctlText(Option<String>);

impl From<&Path> for BoundedSysctlText {
    fn from(path: &Path) -> Self {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(path)
        else {
            return Self(None);
        };
        let mut content = String::new();
        if file
            .take(MAX_SYSCTL_BYTES)
            .read_to_string(&mut content)
            .is_ok()
        {
            Self(Some(content))
        } else {
            Self(None)
        }
    }
}

pub(super) struct LinuxEnvProbe;

impl From<LinuxEnvProbe> for LinuxCefEnvironment {
    fn from(_probe: LinuxEnvProbe) -> Self {
        let wayland_display = std::env::var("WAYLAND_DISPLAY").ok();
        let x11_display = std::env::var("DISPLAY").ok();
        let xdg_session_type = std::env::var("XDG_SESSION_TYPE").ok();
        let ozone_override = std::env::var("VMUX_CEF_OZONE_PLATFORM").ok();
        let force_software_osr = std::env::var("VMUX_CEF_SOFTWARE_OSR")
            .ok()
            .is_some_and(|value| matches!(value.trim(), "1" | "true" | "TRUE"));
        let disable_sandbox_override = std::env::var("VMUX_CEF_NO_SANDBOX")
            .ok()
            .is_some_and(|value| matches!(value.trim(), "1" | "true" | "TRUE"));
        let unprivileged_userns_clone =
            BoundedSysctlText::from(Path::new("/proc/sys/kernel/unprivileged_userns_clone"))
                .0
                .and_then(|raw| LinuxSysctlBool::from(raw.as_str()).0)
                .or(Some(true));
        let has_setuid_chrome_sandbox = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("chrome-sandbox")))
            .and_then(|path| fs::metadata(path).ok())
            .is_some_and(|meta| meta.uid() == 0 && (meta.mode() & SETUID_BIT) != 0);
        let inside_container =
            Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists();
        let dmabuf_supported = Path::new("/dev/dri").exists();
        let vulkan_supported = dmabuf_supported
            && (Path::new("/usr/share/vulkan/icd.d").exists()
                || Path::new("/etc/vulkan/icd.d").exists()
                || std::env::var_os("VK_ICD_FILENAMES").is_some());
        let current_desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let dbus_session_address_present =
            std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|value| !value.is_empty());
        let is_test_session = std::env::var_os("VMUX_TEST").is_some();
        let override_store = std::env::var("VMUX_CEF_PASSWORD_STORE").ok();
        Self {
            wayland_display,
            x11_display,
            xdg_session_type,
            ozone_override,
            dmabuf_supported,
            vulkan_supported,
            force_software_osr,
            sandbox: LinuxSandboxProbe {
                unprivileged_userns_clone,
                has_setuid_chrome_sandbox,
                inside_container,
                disable_sandbox_override,
            },
            password_store: LinuxPasswordStoreProbe {
                current_desktop,
                dbus_session_address_present,
                is_test_session,
                override_store,
            },
        }
    }
}

pub(crate) struct Host;

impl BrowserPlatform for Host {
    fn configure_cef_plugin(mut plugin: CefPlugin) -> CefPlugin {
        let env = LinuxCefEnvironment::from(LinuxEnvProbe);
        let policy = LinuxPresentationPolicy::from(&env);
        let additions = LinuxCefSwitches::from(policy);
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
        plugin
    }

    fn install_host_focus(app: &mut App) {
        app.add_plugins(host_focus::HostFocusPlatformPlugin);
    }

    fn install_page_backend(_app: &mut App) {}

    fn windowed_view_matches_window(browsers: &Browsers, owner: Entity, _host: Entity) -> bool {
        browsers.has_browser(owner) && browsers.is_windowed(&owner) == Some(true)
    }

    fn supports_auth_modal() -> bool {
        false
    }

    fn external_open_command(url: &str) -> Command {
        let mut cmd = Command::new("xdg-open");
        cmd.arg(url);
        cmd
    }
}

pub(crate) struct LinuxBrowserPlugin;

impl Plugin for LinuxBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(wake::WakePlatformPlugin);
    }
}
