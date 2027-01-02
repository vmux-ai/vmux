use std::env;
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::Command;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::{Browsers, CefPlugin, has_browser, is_windowed};
use vmux_path::EnvText;

pub(crate) use host_focus::HostFocusPlatformPlugin;

use super::linux_codec::{
    LinuxCefEnvironment, LinuxCefSwitches, LinuxPasswordStoreProbe, LinuxPresentationPolicy,
    LinuxSandboxProbe, LinuxSysctlBool,
};
use super::{ConfiguredCefPlugin, ExternalOpenCommand, WindowedViewWindowMatch};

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
        let flag = |key: &str| {
            EnvText::from(key)
                .0
                .is_some_and(|v| matches!(v.trim(), "1" | "true" | "TRUE"))
        };
        let wayland_display = EnvText::from("WAYLAND_DISPLAY").0;
        let x11_display = EnvText::from("DISPLAY").0;
        let xdg_session_type = EnvText::from("XDG_SESSION_TYPE").0;
        let ozone_override = EnvText::from("VMUX_CEF_OZONE_PLATFORM").0;
        let force_software_osr = flag("VMUX_CEF_SOFTWARE_OSR");
        let disable_sandbox_override = flag("VMUX_CEF_NO_SANDBOX");
        let vk_icd_filenames_present = EnvText::from("VK_ICD_FILENAMES").0.is_some();
        let current_desktop = EnvText::from("XDG_CURRENT_DESKTOP").0.unwrap_or_default();
        let dbus_session_address_present = EnvText::from("DBUS_SESSION_BUS_ADDRESS").0.is_some();
        let is_test_session = EnvText::from("VMUX_TEST").0.is_some();
        let override_store = EnvText::from("VMUX_CEF_PASSWORD_STORE").0;
        let unprivileged_userns_clone =
            BoundedSysctlText::from(Path::new("/proc/sys/kernel/unprivileged_userns_clone"))
                .0
                .and_then(|raw| LinuxSysctlBool::from(raw.as_str()).0)
                .or(Some(true));
        let has_setuid_sandbox = env::current_exe()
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
                || vk_icd_filenames_present);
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
                has_setuid_sandbox,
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

pub(crate) const SUPPORTS_AUTH_MODAL: bool = false;

impl From<&mut CefPlugin> for ConfiguredCefPlugin {
    fn from(plugin: &mut CefPlugin) -> Self {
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
        Self(())
    }
}

impl From<(&Browsers, Entity, Entity)> for WindowedViewWindowMatch {
    fn from((browsers, owner, _host): (&Browsers, Entity, Entity)) -> Self {
        Self(has_browser(browsers, owner) && is_windowed(browsers, &owner) == Some(true))
    }
}

impl From<&str> for ExternalOpenCommand {
    fn from(url: &str) -> Self {
        let mut cmd = Command::new("xdg-open");
        cmd.arg(url);
        Self(cmd)
    }
}

pub(crate) struct LinuxBrowserPlugin;

impl Plugin for LinuxBrowserPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(wake::WakePlatformPlugin);
    }
}
