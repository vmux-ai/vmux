use std::time::Duration;

use serde::{Deserialize, Serialize};

pub(crate) const LINUX_INTERACTION_WAKE_MS: u64 = 16;
pub(crate) const LINUX_MIN_REFRESH_WAKE_MS: u64 = 8;
pub(crate) const LINUX_WAYLAND_IDLE_WAKE_MS: u64 = 125;
pub(crate) const LINUX_X11_IDLE_WAKE_MS: u64 = 100;
pub(crate) const LINUX_BACKGROUND_WAKE_MS: u64 = 500;
pub(crate) const LINUX_HEADLESS_WAKE_MS: u64 = 250;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxDisplayServer {
    Wayland,
    X11,
    WaylandWithXwayland,
    #[default]
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxOzoneMode {
    Wayland,
    X11,
    #[default]
    Auto,
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxSurfaceMode {
    DmabufVulkanShared,
    VulkanOsr,
    #[default]
    SoftwareOsr,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxSysctlBool(pub(crate) Option<bool>);

impl From<&str> for LinuxSysctlBool {
    fn from(raw: &str) -> Self {
        match raw.trim() {
            "1" => Self(Some(true)),
            "0" => Self(Some(false)),
            _ => Self(None),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxSandboxProbe {
    pub(crate) unprivileged_userns_clone: Option<bool>,
    pub(crate) has_setuid_chrome_sandbox: bool,
    pub(crate) inside_container: bool,
    pub(crate) disable_sandbox_override: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxSandboxMode {
    UserNamespace,
    SetuidHelper,
    Disabled,
}

impl From<LinuxSandboxProbe> for LinuxSandboxMode {
    fn from(probe: LinuxSandboxProbe) -> Self {
        if probe.disable_sandbox_override {
            return Self::Disabled;
        }
        if probe.unprivileged_userns_clone == Some(true) && !probe.inside_container {
            return Self::UserNamespace;
        }
        if probe.has_setuid_chrome_sandbox {
            return Self::SetuidHelper;
        }
        Self::Disabled
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxPasswordStore {
    GnomeLibsecret,
    Kwallet6,
    #[default]
    Basic,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPasswordStoreProbe {
    pub(crate) current_desktop: String,
    pub(crate) dbus_session_address_present: bool,
    pub(crate) is_test_session: bool,
    pub(crate) override_store: Option<String>,
}

impl From<&LinuxPasswordStoreProbe> for LinuxPasswordStore {
    fn from(probe: &LinuxPasswordStoreProbe) -> Self {
        if probe.is_test_session {
            return Self::Basic;
        }
        if let Some(override_store) = probe.override_store.as_deref() {
            match override_store.trim().to_ascii_lowercase().as_str() {
                "basic" => return Self::Basic,
                "gnome-libsecret" | "secret-service" | "libsecret" => return Self::GnomeLibsecret,
                "kwallet6" | "kwallet" => return Self::Kwallet6,
                _ => {}
            }
        }
        if !probe.dbus_session_address_present {
            return Self::Basic;
        }
        for segment in probe.current_desktop.split(':') {
            let desktop = segment.trim().to_ascii_lowercase();
            if matches!(desktop.as_str(), "kde" | "plasma") {
                return Self::Kwallet6;
            }
            if matches!(
                desktop.as_str(),
                "gnome"
                    | "ubuntu"
                    | "cinnamon"
                    | "mate"
                    | "xfce"
                    | "pantheon"
                    | "budgie"
                    | "sway"
                    | "hyprland"
                    | "wlroots"
                    | "cosmic"
            ) {
                return Self::GnomeLibsecret;
            }
        }
        Self::GnomeLibsecret
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxCefEnvironment {
    pub(crate) wayland_display: Option<String>,
    pub(crate) x11_display: Option<String>,
    pub(crate) xdg_session_type: Option<String>,
    pub(crate) ozone_override: Option<String>,
    pub(crate) dmabuf_supported: bool,
    pub(crate) vulkan_supported: bool,
    pub(crate) force_software_osr: bool,
    pub(crate) sandbox: LinuxSandboxProbe,
    pub(crate) password_store: LinuxPasswordStoreProbe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxPresentationPolicy {
    pub(crate) display_server: LinuxDisplayServer,
    pub(crate) ozone: LinuxOzoneMode,
    pub(crate) surface: LinuxSurfaceMode,
    pub(crate) sandbox: LinuxSandboxMode,
    pub(crate) password_store: LinuxPasswordStore,
}

impl From<&LinuxCefEnvironment> for LinuxPresentationPolicy {
    fn from(env: &LinuxCefEnvironment) -> Self {
        let has_wayland = env
            .wayland_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty());
        let has_x11 = env
            .x11_display
            .as_deref()
            .is_some_and(|v| !v.trim().is_empty());
        let session = env
            .xdg_session_type
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let display_server = match (has_wayland, has_x11, session.as_str()) {
            (true, true, "x11") => LinuxDisplayServer::X11,
            (true, true, _) => LinuxDisplayServer::WaylandWithXwayland,
            (true, false, _) => LinuxDisplayServer::Wayland,
            (false, true, _) => LinuxDisplayServer::X11,
            (false, false, _) => LinuxDisplayServer::Headless,
        };
        let ozone = match env
            .ozone_override
            .as_deref()
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("wayland") => LinuxOzoneMode::Wayland,
            Some("x11") => LinuxOzoneMode::X11,
            Some("auto") => LinuxOzoneMode::Auto,
            Some("headless") => LinuxOzoneMode::Headless,
            _ => match display_server {
                LinuxDisplayServer::Wayland => LinuxOzoneMode::Wayland,
                LinuxDisplayServer::WaylandWithXwayland => LinuxOzoneMode::Auto,
                LinuxDisplayServer::X11 => LinuxOzoneMode::X11,
                LinuxDisplayServer::Headless => LinuxOzoneMode::Headless,
            },
        };
        let surface = if env.force_software_osr || display_server == LinuxDisplayServer::Headless {
            LinuxSurfaceMode::SoftwareOsr
        } else if env.dmabuf_supported && env.vulkan_supported {
            LinuxSurfaceMode::DmabufVulkanShared
        } else if env.vulkan_supported {
            LinuxSurfaceMode::VulkanOsr
        } else {
            LinuxSurfaceMode::SoftwareOsr
        };
        Self {
            display_server,
            ozone,
            surface,
            sandbox: LinuxSandboxMode::from(env.sandbox),
            password_store: LinuxPasswordStore::from(&env.password_store),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct LinuxCefSwitches {
    pub(crate) switches: Vec<&'static str>,
    pub(crate) switch_values: Vec<(&'static str, &'static str)>,
}

impl From<LinuxPresentationPolicy> for LinuxCefSwitches {
    fn from(policy: LinuxPresentationPolicy) -> Self {
        let mut switches = Vec::new();
        let mut switch_values = Vec::new();
        match policy.ozone {
            LinuxOzoneMode::Wayland => {
                switch_values.push(("ozone-platform", "wayland"));
                switch_values.push(("ozone-platform-hint", "auto"));
            }
            LinuxOzoneMode::X11 => {
                switch_values.push(("ozone-platform", "x11"));
            }
            LinuxOzoneMode::Auto => {
                switch_values.push(("ozone-platform-hint", "auto"));
            }
            LinuxOzoneMode::Headless => {
                switches.push("headless");
                switch_values.push(("ozone-platform", "headless"));
            }
        }
        match policy.surface {
            LinuxSurfaceMode::DmabufVulkanShared => {
                switches.push("enable-gpu-rasterization");
                switch_values.push(("enable-features", "Vulkan,UseOzonePlatform"));
            }
            LinuxSurfaceMode::VulkanOsr => {
                switches.push("disable-gpu-vsync");
                switch_values.push(("enable-features", "Vulkan"));
            }
            LinuxSurfaceMode::SoftwareOsr => {
                switches.push("disable-gpu");
                switches.push("disable-gpu-compositing");
            }
        }
        if policy.sandbox == LinuxSandboxMode::Disabled {
            switches.push("no-sandbox");
            switches.push("disable-setuid-sandbox");
        }
        let store_value = match policy.password_store {
            LinuxPasswordStore::GnomeLibsecret => "gnome-libsecret",
            LinuxPasswordStore::Kwallet6 => "kwallet6",
            LinuxPasswordStore::Basic => "basic",
        };
        switch_values.push(("password-store", store_value));
        Self {
            switches,
            switch_values,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxWakeInput {
    pub(crate) display_server: LinuxDisplayServer,
    pub(crate) window_focused: bool,
    pub(crate) interacting: bool,
    pub(crate) pending_scheme_replies: bool,
    pub(crate) refresh_millihertz: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxWakeInterval {
    pub(crate) interval_ms: u64,
    pub(crate) reactive_only: bool,
}

impl From<LinuxWakeInput> for LinuxWakeInterval {
    fn from(input: LinuxWakeInput) -> Self {
        let interval_ms = if input.pending_scheme_replies || input.interacting {
            match input.refresh_millihertz.filter(|&mhz| mhz > 0) {
                Some(mhz) => {
                    let frame_ms = (1_000_000_u64 / u64::from(mhz))
                        .clamp(LINUX_MIN_REFRESH_WAKE_MS, LINUX_INTERACTION_WAKE_MS);
                    frame_ms.min(LINUX_INTERACTION_WAKE_MS)
                }
                None => LINUX_INTERACTION_WAKE_MS,
            }
        } else if input.display_server == LinuxDisplayServer::Headless {
            LINUX_HEADLESS_WAKE_MS
        } else if !input.window_focused {
            LINUX_BACKGROUND_WAKE_MS
        } else {
            match input.display_server {
                LinuxDisplayServer::Wayland | LinuxDisplayServer::WaylandWithXwayland => {
                    LINUX_WAYLAND_IDLE_WAKE_MS
                }
                LinuxDisplayServer::X11 => LINUX_X11_IDLE_WAKE_MS,
                LinuxDisplayServer::Headless => LINUX_HEADLESS_WAKE_MS,
            }
        };
        Self {
            interval_ms,
            reactive_only: true,
        }
    }
}

impl From<LinuxWakeInterval> for Duration {
    fn from(wake: LinuxWakeInterval) -> Self {
        Duration::from_millis(wake.interval_ms)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxFocusSnapshot {
    pub(crate) window_focused: bool,
    pub(crate) popup_active: bool,
    pub(crate) winit_intent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxFocusDecision {
    PreservePopup,
    Unfocused,
    SurfaceOwnsFocus,
    WinitHostFocused,
}

impl From<LinuxFocusSnapshot> for LinuxFocusDecision {
    fn from(snapshot: LinuxFocusSnapshot) -> Self {
        if snapshot.popup_active {
            return Self::PreservePopup;
        }
        if !snapshot.window_focused {
            return Self::Unfocused;
        }
        if !snapshot.winit_intent {
            return Self::SurfaceOwnsFocus;
        }
        Self::WinitHostFocused
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxFocusTransition {
    pub(crate) next_pending: bool,
    pub(crate) release_keys: bool,
}

impl From<(bool, LinuxFocusDecision)> for LinuxFocusTransition {
    fn from((was_pending, decision): (bool, LinuxFocusDecision)) -> Self {
        match decision {
            LinuxFocusDecision::WinitHostFocused if was_pending => Self {
                next_pending: false,
                release_keys: true,
            },
            LinuxFocusDecision::SurfaceOwnsFocus | LinuxFocusDecision::Unfocused => Self {
                next_pending: true,
                release_keys: false,
            },
            LinuxFocusDecision::WinitHostFocused | LinuxFocusDecision::PreservePopup => Self {
                next_pending: false,
                release_keys: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_wayland_dmabuf_vulkan_userns_and_gnome_libsecret() {
        let env = LinuxCefEnvironment {
            wayland_display: Some("wayland-0".to_string()),
            x11_display: None,
            xdg_session_type: Some("wayland".to_string()),
            ozone_override: None,
            dmabuf_supported: true,
            vulkan_supported: true,
            force_software_osr: false,
            sandbox: LinuxSandboxProbe {
                unprivileged_userns_clone: LinuxSysctlBool::from("1\n").0,
                has_setuid_chrome_sandbox: false,
                inside_container: false,
                disable_sandbox_override: false,
            },
            password_store: LinuxPasswordStoreProbe {
                current_desktop: "ubuntu:GNOME".to_string(),
                dbus_session_address_present: true,
                is_test_session: false,
                override_store: None,
            },
        };
        let policy = LinuxPresentationPolicy::from(&env);
        assert_eq!(policy.display_server, LinuxDisplayServer::Wayland);
        assert_eq!(policy.ozone, LinuxOzoneMode::Wayland);
        assert_eq!(policy.surface, LinuxSurfaceMode::DmabufVulkanShared);
        assert_eq!(policy.sandbox, LinuxSandboxMode::UserNamespace);
        assert_eq!(policy.password_store, LinuxPasswordStore::GnomeLibsecret);

        let flags = LinuxCefSwitches::from(policy);
        assert!(flags.switch_values.contains(&("ozone-platform", "wayland")));
        assert!(
            flags
                .switch_values
                .contains(&("ozone-platform-hint", "auto"))
        );
        assert!(flags.switches.contains(&"enable-gpu-rasterization"));
        assert!(
            flags
                .switch_values
                .contains(&("enable-features", "Vulkan,UseOzonePlatform"))
        );
        assert!(!flags.switches.contains(&"no-sandbox"));
        assert!(
            flags
                .switch_values
                .contains(&("password-store", "gnome-libsecret"))
        );
    }

    #[test]
    fn selects_x11_vulkan_osr_setuid_sandbox_and_kwallet6() {
        let env = LinuxCefEnvironment {
            wayland_display: None,
            x11_display: Some(":0".to_string()),
            xdg_session_type: Some("x11".to_string()),
            ozone_override: None,
            dmabuf_supported: false,
            vulkan_supported: true,
            force_software_osr: false,
            sandbox: LinuxSandboxProbe {
                unprivileged_userns_clone: LinuxSysctlBool::from("0").0,
                has_setuid_chrome_sandbox: true,
                inside_container: false,
                disable_sandbox_override: false,
            },
            password_store: LinuxPasswordStoreProbe {
                current_desktop: "KDE".to_string(),
                dbus_session_address_present: true,
                is_test_session: false,
                override_store: None,
            },
        };
        let policy = LinuxPresentationPolicy::from(&env);
        assert_eq!(policy.display_server, LinuxDisplayServer::X11);
        assert_eq!(policy.ozone, LinuxOzoneMode::X11);
        assert_eq!(policy.surface, LinuxSurfaceMode::VulkanOsr);
        assert_eq!(policy.sandbox, LinuxSandboxMode::SetuidHelper);
        assert_eq!(policy.password_store, LinuxPasswordStore::Kwallet6);

        let flags = LinuxCefSwitches::from(policy);
        assert!(flags.switch_values.contains(&("ozone-platform", "x11")));
        assert!(flags.switches.contains(&"disable-gpu-vsync"));
        assert!(flags.switch_values.contains(&("enable-features", "Vulkan")));
        assert!(!flags.switches.contains(&"no-sandbox"));
        assert!(
            flags
                .switch_values
                .contains(&("password-store", "kwallet6"))
        );
    }

    #[test]
    fn falls_back_to_headless_software_osr_no_sandbox_and_basic_store() {
        let env = LinuxCefEnvironment {
            wayland_display: None,
            x11_display: None,
            xdg_session_type: None,
            ozone_override: None,
            dmabuf_supported: true,
            vulkan_supported: true,
            force_software_osr: false,
            sandbox: LinuxSandboxProbe {
                unprivileged_userns_clone: Some(true),
                has_setuid_chrome_sandbox: false,
                inside_container: true,
                disable_sandbox_override: false,
            },
            password_store: LinuxPasswordStoreProbe {
                current_desktop: "GNOME".to_string(),
                dbus_session_address_present: false,
                is_test_session: false,
                override_store: None,
            },
        };
        let policy = LinuxPresentationPolicy::from(&env);
        assert_eq!(policy.display_server, LinuxDisplayServer::Headless);
        assert_eq!(policy.ozone, LinuxOzoneMode::Headless);
        assert_eq!(policy.surface, LinuxSurfaceMode::SoftwareOsr);
        assert_eq!(policy.sandbox, LinuxSandboxMode::Disabled);
        assert_eq!(policy.password_store, LinuxPasswordStore::Basic);

        let flags = LinuxCefSwitches::from(policy);
        assert!(flags.switches.contains(&"headless"));
        assert!(
            flags
                .switch_values
                .contains(&("ozone-platform", "headless"))
        );
        assert!(flags.switches.contains(&"disable-gpu"));
        assert!(flags.switches.contains(&"disable-gpu-compositing"));
        assert!(flags.switches.contains(&"no-sandbox"));
        assert!(flags.switches.contains(&"disable-setuid-sandbox"));
        assert!(flags.switch_values.contains(&("password-store", "basic")));
    }

    #[test]
    fn xwayland_uses_auto_ozone_and_test_session_forces_basic_password_store() {
        let env = LinuxCefEnvironment {
            wayland_display: Some("wayland-1".to_string()),
            x11_display: Some(":1".to_string()),
            xdg_session_type: Some("wayland".to_string()),
            ozone_override: None,
            dmabuf_supported: false,
            vulkan_supported: false,
            force_software_osr: false,
            sandbox: LinuxSandboxProbe::default(),
            password_store: LinuxPasswordStoreProbe {
                current_desktop: "KDE".to_string(),
                dbus_session_address_present: true,
                is_test_session: true,
                override_store: Some("kwallet6".to_string()),
            },
        };
        let policy = LinuxPresentationPolicy::from(&env);
        assert_eq!(
            policy.display_server,
            LinuxDisplayServer::WaylandWithXwayland
        );
        assert_eq!(policy.ozone, LinuxOzoneMode::Auto);
        assert_eq!(policy.surface, LinuxSurfaceMode::SoftwareOsr);
        assert_eq!(policy.password_store, LinuxPasswordStore::Basic);

        let flags = LinuxCefSwitches::from(policy);
        assert!(
            flags
                .switch_values
                .contains(&("ozone-platform-hint", "auto"))
        );
        assert!(
            !flags
                .switch_values
                .iter()
                .any(|(k, _)| *k == "ozone-platform")
        );
    }

    #[test]
    fn reactive_wake_pacing_preserves_non_continuous_throttling() {
        let wayland_idle = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::Wayland,
            window_focused: true,
            interacting: false,
            pending_scheme_replies: false,
            refresh_millihertz: Some(120_000),
        });
        assert!(wayland_idle.reactive_only);
        assert_eq!(Duration::from(wayland_idle), Duration::from_millis(125));

        let x11_idle = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::X11,
            window_focused: true,
            interacting: false,
            pending_scheme_replies: false,
            refresh_millihertz: Some(60_000),
        });
        assert!(x11_idle.reactive_only);
        assert_eq!(Duration::from(x11_idle), Duration::from_millis(100));

        let background = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::Wayland,
            window_focused: false,
            interacting: false,
            pending_scheme_replies: false,
            refresh_millihertz: Some(120_000),
        });
        assert!(background.reactive_only);
        assert_eq!(Duration::from(background), Duration::from_millis(500));

        let interactive_120hz = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::Wayland,
            window_focused: true,
            interacting: true,
            pending_scheme_replies: false,
            refresh_millihertz: Some(120_000),
        });
        assert!(interactive_120hz.reactive_only);
        assert_eq!(Duration::from(interactive_120hz), Duration::from_millis(8));

        let pending_reply = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::Headless,
            window_focused: false,
            interacting: false,
            pending_scheme_replies: true,
            refresh_millihertz: None,
        });
        assert!(pending_reply.reactive_only);
        assert_eq!(Duration::from(pending_reply), Duration::from_millis(16));

        let headless_idle = LinuxWakeInterval::from(LinuxWakeInput {
            display_server: LinuxDisplayServer::Headless,
            window_focused: false,
            interacting: false,
            pending_scheme_replies: false,
            refresh_millihertz: None,
        });
        assert!(headless_idle.reactive_only);
        assert_eq!(Duration::from(headless_idle), Duration::from_millis(250));
    }

    #[test]
    fn linux_focus_guard_preserves_popups_and_releases_keys_on_handoff() {
        let popup = LinuxFocusDecision::from(LinuxFocusSnapshot {
            window_focused: true,
            popup_active: true,
            winit_intent: true,
        });
        assert_eq!(popup, LinuxFocusDecision::PreservePopup);
        assert!(!LinuxFocusTransition::from((true, popup)).release_keys);

        let surface = LinuxFocusDecision::from(LinuxFocusSnapshot {
            window_focused: true,
            popup_active: false,
            winit_intent: false,
        });
        let pending = LinuxFocusTransition::from((false, surface));
        assert!(pending.next_pending);
        assert!(!pending.release_keys);

        let host = LinuxFocusDecision::from(LinuxFocusSnapshot {
            window_focused: true,
            popup_active: false,
            winit_intent: true,
        });
        let reclaimed = LinuxFocusTransition::from((pending.next_pending, host));
        assert!(!reclaimed.next_pending);
        assert!(reclaimed.release_keys);
        assert!(!LinuxFocusTransition::from((reclaimed.next_pending, host)).release_keys);
    }
}
