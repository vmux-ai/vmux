use serde::{Deserialize, Serialize};

pub(crate) const WIN32_STANDARD_DPI: f32 = 96.0;
pub(crate) const WIN32_MIN_SCALE_FACTOR: f32 = 0.5;
pub(crate) const WIN32_MAX_SCALE_FACTOR: f32 = 4.0;
pub(crate) const WIN32_WHEEL_DELTA: i32 = 120;
pub(crate) const WIN32_DEFAULT_SCROLL_LINES: f32 = 3.0;
pub(crate) const WIN32_MAX_SCROLL_LINES: u32 = 120;
pub(crate) const WIN32_PIXELS_PER_SCROLL_LINE: f32 = 40.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum WindowsSurfaceBackend {
    #[default]
    AngleD3d11SharedTexture,
    OsrSoftwareFallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsCefEnvironment {
    pub(crate) disable_gpu_sandbox: bool,
    pub(crate) force_software_osr: bool,
    pub(crate) remote_desktop: bool,
    pub(crate) headless: bool,
    pub(crate) d3d11_shared_texture_supported: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WindowsPresentationPolicy {
    pub(crate) surface: WindowsSurfaceBackend,
    pub(crate) use_angle_d3d11: bool,
    pub(crate) disable_gpu_sandbox: bool,
    pub(crate) enable_osr_shared_texture: bool,
}

impl From<&WindowsCefEnvironment> for WindowsPresentationPolicy {
    fn from(env: &WindowsCefEnvironment) -> Self {
        let software = env.force_software_osr
            || env.headless
            || env.remote_desktop
            || !env.d3d11_shared_texture_supported;
        if software {
            return Self {
                surface: WindowsSurfaceBackend::OsrSoftwareFallback,
                use_angle_d3d11: false,
                disable_gpu_sandbox: true,
                enable_osr_shared_texture: false,
            };
        }
        Self {
            surface: WindowsSurfaceBackend::AngleD3d11SharedTexture,
            use_angle_d3d11: true,
            disable_gpu_sandbox: env.disable_gpu_sandbox,
            enable_osr_shared_texture: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct WindowsCefSwitches {
    pub(crate) switches: Vec<&'static str>,
    pub(crate) switch_values: Vec<(&'static str, &'static str)>,
}

impl From<WindowsPresentationPolicy> for WindowsCefSwitches {
    fn from(policy: WindowsPresentationPolicy) -> Self {
        let mut switches = Vec::new();
        let mut switch_values = Vec::new();
        if policy.disable_gpu_sandbox {
            switches.push("disable-gpu-sandbox");
        }
        match policy.surface {
            WindowsSurfaceBackend::AngleD3d11SharedTexture => {
                if policy.use_angle_d3d11 {
                    switch_values.push(("use-gl", "angle"));
                    switch_values.push(("use-angle", "d3d11"));
                }
                if policy.enable_osr_shared_texture {
                    switches.push("enable-begin-frame-scheduling");
                }
            }
            WindowsSurfaceBackend::OsrSoftwareFallback => {
                switches.push("disable-gpu");
                switches.push("disable-gpu-compositing");
                switches.push("disable-d3d11");
            }
        }
        Self {
            switches,
            switch_values,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32WindowDpi(pub(crate) u32);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Win32DeviceScaleFactor(pub(crate) f32);

impl Default for Win32DeviceScaleFactor {
    fn default() -> Self {
        Self(1.0)
    }
}

impl From<Win32WindowDpi> for Win32DeviceScaleFactor {
    fn from(dpi: Win32WindowDpi) -> Self {
        if dpi.0 == 0 {
            return Self(1.0);
        }
        let ratio = (dpi.0 as f32) / WIN32_STANDARD_DPI;
        if !ratio.is_finite() || ratio <= 0.0 {
            return Self(1.0);
        }
        Self(ratio.clamp(WIN32_MIN_SCALE_FACTOR, WIN32_MAX_SCALE_FACTOR))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32ClientPoint {
    pub(crate) x: i32,
    pub(crate) y: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Win32DipPoint {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl From<(Win32ClientPoint, Win32DeviceScaleFactor)> for Win32DipPoint {
    fn from((point, scale): (Win32ClientPoint, Win32DeviceScaleFactor)) -> Self {
        let factor = if scale.0.is_finite() && scale.0 > 0.0 {
            scale.0
        } else {
            1.0
        };
        Self {
            x: (point.x as f32) / factor,
            y: (point.y as f32) / factor,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32WheelInput {
    pub(crate) raw_delta_x: i16,
    pub(crate) raw_delta_y: i16,
    pub(crate) lines_per_notch: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Win32NormalizedWheel {
    pub(crate) notches_x: f32,
    pub(crate) notches_y: f32,
    pub(crate) delta_x: f32,
    pub(crate) delta_y: f32,
}

impl From<Win32WheelInput> for Win32NormalizedWheel {
    fn from(input: Win32WheelInput) -> Self {
        let notches_x = f32::from(input.raw_delta_x) / (WIN32_WHEEL_DELTA as f32);
        let notches_y = f32::from(input.raw_delta_y) / (WIN32_WHEEL_DELTA as f32);
        let lines = if input.lines_per_notch == 0 {
            WIN32_DEFAULT_SCROLL_LINES
        } else {
            input.lines_per_notch.min(WIN32_MAX_SCROLL_LINES) as f32
        };
        let pixels_per_notch = lines * WIN32_PIXELS_PER_SCROLL_LINE;
        Self {
            notches_x,
            notches_y,
            delta_x: notches_x * pixels_per_notch,
            delta_y: notches_y * pixels_per_notch,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32FocusSnapshot {
    pub(crate) host_hwnd: isize,
    pub(crate) foreground_hwnd: isize,
    pub(crate) focused_hwnd: isize,
    pub(crate) host_valid: bool,
    pub(crate) popup_active: bool,
    pub(crate) winit_intent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Win32FocusDecision {
    IgnoreInvalid,
    PreservePopup,
    NoReclaimNeeded,
    DeferForeground,
    AlreadyHost,
    ReclaimHost,
}

impl From<Win32FocusSnapshot> for Win32FocusDecision {
    fn from(snapshot: Win32FocusSnapshot) -> Self {
        if !snapshot.host_valid || snapshot.host_hwnd == 0 {
            return Self::IgnoreInvalid;
        }
        if snapshot.popup_active {
            return Self::PreservePopup;
        }
        if !snapshot.winit_intent {
            return Self::NoReclaimNeeded;
        }
        if snapshot.foreground_hwnd != snapshot.host_hwnd {
            return Self::DeferForeground;
        }
        if snapshot.focused_hwnd == snapshot.host_hwnd {
            return Self::AlreadyHost;
        }
        Self::ReclaimHost
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Win32FocusTransition {
    pub(crate) next_pending: bool,
    pub(crate) call_set_focus: bool,
    pub(crate) release_keys: bool,
}

impl From<(bool, Win32FocusDecision)> for Win32FocusTransition {
    fn from((was_pending, decision): (bool, Win32FocusDecision)) -> Self {
        match decision {
            Win32FocusDecision::ReclaimHost => Self {
                next_pending: false,
                call_set_focus: true,
                release_keys: true,
            },
            Win32FocusDecision::DeferForeground => Self {
                next_pending: true,
                call_set_focus: false,
                release_keys: false,
            },
            Win32FocusDecision::AlreadyHost if was_pending => Self {
                next_pending: false,
                call_set_focus: false,
                release_keys: true,
            },
            Win32FocusDecision::AlreadyHost
            | Win32FocusDecision::PreservePopup
            | Win32FocusDecision::NoReclaimNeeded
            | Win32FocusDecision::IgnoreInvalid => Self {
                next_pending: false,
                call_set_focus: false,
                release_keys: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_angle_d3d11_shared_texture_for_interactive_desktop() {
        let env = WindowsCefEnvironment {
            disable_gpu_sandbox: true,
            force_software_osr: false,
            remote_desktop: false,
            headless: false,
            d3d11_shared_texture_supported: true,
        };
        let policy = WindowsPresentationPolicy::from(&env);
        assert_eq!(
            policy,
            WindowsPresentationPolicy {
                surface: WindowsSurfaceBackend::AngleD3d11SharedTexture,
                use_angle_d3d11: true,
                disable_gpu_sandbox: true,
                enable_osr_shared_texture: true,
            }
        );
        let flags = WindowsCefSwitches::from(policy);
        assert!(flags.switches.contains(&"disable-gpu-sandbox"));
        assert!(flags.switches.contains(&"enable-begin-frame-scheduling"));
        assert!(flags.switch_values.contains(&("use-gl", "angle")));
        assert!(flags.switch_values.contains(&("use-angle", "d3d11")));
        assert!(!flags.switches.contains(&"disable-gpu"));
    }

    #[test]
    fn falls_back_to_osr_software_under_rdp_headless_or_override() {
        let cases = [
            WindowsCefEnvironment {
                remote_desktop: true,
                d3d11_shared_texture_supported: true,
                ..Default::default()
            },
            WindowsCefEnvironment {
                headless: true,
                d3d11_shared_texture_supported: true,
                ..Default::default()
            },
            WindowsCefEnvironment {
                force_software_osr: true,
                d3d11_shared_texture_supported: true,
                ..Default::default()
            },
            WindowsCefEnvironment {
                d3d11_shared_texture_supported: false,
                ..Default::default()
            },
        ];
        for env in cases {
            let policy = WindowsPresentationPolicy::from(&env);
            assert_eq!(policy.surface, WindowsSurfaceBackend::OsrSoftwareFallback);
            assert!(!policy.use_angle_d3d11);
            assert!(!policy.enable_osr_shared_texture);
            let flags = WindowsCefSwitches::from(policy);
            assert!(flags.switches.contains(&"disable-gpu-sandbox"));
            assert!(flags.switches.contains(&"disable-gpu"));
            assert!(flags.switches.contains(&"disable-gpu-compositing"));
            assert!(flags.switches.contains(&"disable-d3d11"));
            assert!(flags.switch_values.is_empty());
        }
    }

    #[test]
    fn computes_high_dpi_device_scale_factor_and_client_dip_coordinates() {
        assert_eq!(Win32DeviceScaleFactor::from(Win32WindowDpi(0)).0, 1.0);
        assert_eq!(Win32DeviceScaleFactor::from(Win32WindowDpi(96)).0, 1.0);
        assert_eq!(Win32DeviceScaleFactor::from(Win32WindowDpi(120)).0, 1.25);
        assert_eq!(Win32DeviceScaleFactor::from(Win32WindowDpi(144)).0, 1.5);
        assert_eq!(Win32DeviceScaleFactor::from(Win32WindowDpi(192)).0, 2.0);
        assert_eq!(
            Win32DeviceScaleFactor::from(Win32WindowDpi(960)).0,
            WIN32_MAX_SCALE_FACTOR
        );
        assert_eq!(
            Win32DeviceScaleFactor::from(Win32WindowDpi(12)).0,
            WIN32_MIN_SCALE_FACTOR
        );

        let dip = Win32DipPoint::from((
            Win32ClientPoint { x: 300, y: 150 },
            Win32DeviceScaleFactor::from(Win32WindowDpi(144)),
        ));
        assert_eq!(dip, Win32DipPoint { x: 200.0, y: 100.0 });

        let fallback_dip = Win32DipPoint::from((
            Win32ClientPoint { x: 64, y: -32 },
            Win32DeviceScaleFactor(f32::NAN),
        ));
        assert_eq!(fallback_dip, Win32DipPoint { x: 64.0, y: -32.0 });
    }

    #[test]
    fn normalizes_wm_mousewheel_standard_and_high_resolution_deltas() {
        let single_notch = Win32NormalizedWheel::from(Win32WheelInput {
            raw_delta_x: 0,
            raw_delta_y: 120,
            lines_per_notch: 3,
        });
        assert_eq!(single_notch.notches_y, 1.0);
        assert_eq!(single_notch.delta_y, 120.0);
        assert_eq!(single_notch.delta_x, 0.0);

        let high_res = Win32NormalizedWheel::from(Win32WheelInput {
            raw_delta_x: -30,
            raw_delta_y: 15,
            lines_per_notch: 0,
        });
        assert_eq!(high_res.notches_x, -0.25);
        assert_eq!(high_res.notches_y, 0.125);
        assert_eq!(high_res.delta_x, -30.0);
        assert_eq!(high_res.delta_y, 15.0);

        let clamped_lines = Win32NormalizedWheel::from(Win32WheelInput {
            raw_delta_x: 0,
            raw_delta_y: -240,
            lines_per_notch: u32::MAX,
        });
        assert_eq!(clamped_lines.notches_y, -2.0);
        assert_eq!(
            clamped_lines.delta_y,
            -2.0 * (WIN32_MAX_SCROLL_LINES as f32) * WIN32_PIXELS_PER_SCROLL_LINE
        );
    }

    #[test]
    fn popup_focus_guard_preserves_popup_and_reclaims_host_safely() {
        let popup_active = Win32FocusDecision::from(Win32FocusSnapshot {
            host_hwnd: 0x100,
            foreground_hwnd: 0x100,
            focused_hwnd: 0x200,
            host_valid: true,
            popup_active: true,
            winit_intent: true,
        });
        assert_eq!(popup_active, Win32FocusDecision::PreservePopup);
        assert_eq!(
            Win32FocusTransition::from((true, popup_active)),
            Win32FocusTransition {
                next_pending: false,
                call_set_focus: false,
                release_keys: false,
            }
        );

        let background = Win32FocusDecision::from(Win32FocusSnapshot {
            host_hwnd: 0x100,
            foreground_hwnd: 0x999,
            focused_hwnd: 0x200,
            host_valid: true,
            popup_active: false,
            winit_intent: true,
        });
        assert_eq!(background, Win32FocusDecision::DeferForeground);
        let deferred = Win32FocusTransition::from((false, background));
        assert!(deferred.next_pending);
        assert!(!deferred.call_set_focus);
        assert!(!deferred.release_keys);

        let regained = Win32FocusDecision::from(Win32FocusSnapshot {
            host_hwnd: 0x100,
            foreground_hwnd: 0x100,
            focused_hwnd: 0x100,
            host_valid: true,
            popup_active: false,
            winit_intent: true,
        });
        assert_eq!(regained, Win32FocusDecision::AlreadyHost);
        let handoff = Win32FocusTransition::from((deferred.next_pending, regained));
        assert!(!handoff.next_pending);
        assert!(!handoff.call_set_focus);
        assert!(handoff.release_keys);

        let reclaim = Win32FocusDecision::from(Win32FocusSnapshot {
            host_hwnd: 0x100,
            foreground_hwnd: 0x100,
            focused_hwnd: 0x200,
            host_valid: true,
            popup_active: false,
            winit_intent: true,
        });
        assert_eq!(reclaim, Win32FocusDecision::ReclaimHost);
        assert_eq!(
            Win32FocusTransition::from((false, reclaim)),
            Win32FocusTransition {
                next_pending: false,
                call_set_focus: true,
                release_keys: true,
            }
        );

        assert_eq!(
            Win32FocusDecision::from(Win32FocusSnapshot {
                host_hwnd: 0,
                foreground_hwnd: 0,
                focused_hwnd: 0,
                host_valid: false,
                popup_active: false,
                winit_intent: true,
            }),
            Win32FocusDecision::IgnoreInvalid
        );
    }
}
