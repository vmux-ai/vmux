#[cfg(test)]
use crate::backdrop::SurfaceRgb;
use crate::backdrop::{
    BackdropOutcome, SystemAppearance, WindowAppearance, WindowBackdropConfig, WindowGlassStyle,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LinuxDisplayServer {
    Wayland,
    X11,
    #[default]
    Headless,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LinuxCompositor {
    Hyprland,
    KdePlasma,
    Sway,
    Gnome,
    Niri,
    Cosmic,
    WlrootsOther,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum LinuxBackdropProtocol {
    ExtBackgroundEffectV1,
    KdeKwinWaylandBlur,
    KdeX11BlurBehindRegion,
    CompositorRuleBlur,
    #[default]
    SolidOpaque,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LinuxEnvSnapshot<'a> {
    pub wayland_display: Option<&'a str>,
    pub display: Option<&'a str>,
    pub xdg_session_type: Option<&'a str>,
    pub xdg_current_desktop: Option<&'a str>,
    pub desktop_session: Option<&'a str>,
    pub hyprland_instance_signature: Option<&'a str>,
    pub swaysock: Option<&'a str>,
    pub kde_full_session: Option<&'a str>,
    pub gtk_theme: Option<&'a str>,
    pub qt_style_override: Option<&'a str>,
    pub colorfgbg: Option<&'a str>,
    pub advertised_ext_background_effect: bool,
    pub advertised_kde_blur: bool,
}

impl From<&LinuxEnvSnapshot<'_>> for LinuxDisplayServer {
    fn from(env: &LinuxEnvSnapshot<'_>) -> Self {
        if env
            .wayland_display
            .is_some_and(|value| !value.trim().is_empty())
            || env
                .xdg_session_type
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("wayland"))
        {
            return Self::Wayland;
        }
        if env.display.is_some_and(|value| !value.trim().is_empty())
            || env
                .xdg_session_type
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("x11"))
        {
            return Self::X11;
        }
        Self::Headless
    }
}

impl From<&LinuxEnvSnapshot<'_>> for LinuxCompositor {
    fn from(env: &LinuxEnvSnapshot<'_>) -> Self {
        if env
            .hyprland_instance_signature
            .is_some_and(|value| !value.trim().is_empty())
        {
            return Self::Hyprland;
        }
        if env.swaysock.is_some_and(|value| !value.trim().is_empty()) {
            return Self::Sway;
        }
        for desktop_list in [env.xdg_current_desktop, env.desktop_session]
            .into_iter()
            .flatten()
        {
            for raw_token in desktop_list.split(':') {
                let token = raw_token.trim().to_ascii_lowercase();
                if token.is_empty() {
                    continue;
                }
                if token.contains("hyprland") {
                    return Self::Hyprland;
                }
                if token == "kde" || token.contains("plasma") {
                    return Self::KdePlasma;
                }
                if token == "sway" {
                    return Self::Sway;
                }
                if token.contains("gnome") || token == "ubuntu" || token == "pop" {
                    return Self::Gnome;
                }
                if token == "niri" {
                    return Self::Niri;
                }
                if token.contains("cosmic") {
                    return Self::Cosmic;
                }
                if matches!(token.as_str(), "river" | "wayfire" | "labwc" | "wlroots") {
                    return Self::WlrootsOther;
                }
            }
        }
        if env
            .kde_full_session
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("true") || value.trim() == "1")
        {
            return Self::KdePlasma;
        }
        Self::Unknown
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LinuxBackdropInput<'a> {
    pub config: WindowBackdropConfig,
    pub env: LinuxEnvSnapshot<'a>,
    pub config_appearance: SystemAppearance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LinuxBackdropPlan {
    #[cfg(test)]
    pub display_server: LinuxDisplayServer,
    #[cfg(test)]
    pub compositor: LinuxCompositor,
    #[cfg(test)]
    pub protocol: LinuxBackdropProtocol,
    pub transparent_surface: bool,
    pub blur_region_requested: bool,
    #[cfg(test)]
    pub dark_window_variant: bool,
    #[cfg(test)]
    pub fallback_background: SurfaceRgb,
    pub outcome: BackdropOutcome,
}

impl From<LinuxBackdropInput<'_>> for LinuxBackdropPlan {
    fn from(input: LinuxBackdropInput<'_>) -> Self {
        let display_server = LinuxDisplayServer::from(&input.env);
        let compositor = LinuxCompositor::from(&input.env);
        #[cfg(test)]
        let dark_window_variant = {
            let env_appearance = SystemAppearance::from(&input.env);
            let resolved_system = if env_appearance != SystemAppearance::Unknown {
                env_appearance
            } else {
                input.config_appearance
            };
            match input.config.appearance {
                WindowAppearance::Dark => true,
                WindowAppearance::Light => false,
                WindowAppearance::System => !matches!(resolved_system, SystemAppearance::Light),
            }
        };
        #[cfg(not(test))]
        let _ = (input.config_appearance, WindowAppearance::Dark);
        let protocol = match (input.config.style, display_server) {
            (WindowGlassStyle::None, _) | (_, LinuxDisplayServer::Headless) => {
                LinuxBackdropProtocol::SolidOpaque
            }
            (_, LinuxDisplayServer::Wayland) => {
                if input.env.advertised_ext_background_effect {
                    LinuxBackdropProtocol::ExtBackgroundEffectV1
                } else if input.env.advertised_kde_blur || compositor == LinuxCompositor::KdePlasma
                {
                    LinuxBackdropProtocol::KdeKwinWaylandBlur
                } else if compositor == LinuxCompositor::Hyprland {
                    LinuxBackdropProtocol::CompositorRuleBlur
                } else {
                    LinuxBackdropProtocol::SolidOpaque
                }
            }
            (_, LinuxDisplayServer::X11) => {
                if input.env.advertised_kde_blur || compositor == LinuxCompositor::KdePlasma {
                    LinuxBackdropProtocol::KdeX11BlurBehindRegion
                } else {
                    LinuxBackdropProtocol::SolidOpaque
                }
            }
        };
        let (transparent_surface, blur_region_requested, outcome) = match protocol {
            LinuxBackdropProtocol::SolidOpaque => (false, false, BackdropOutcome::SolidFallback),
            LinuxBackdropProtocol::ExtBackgroundEffectV1
            | LinuxBackdropProtocol::KdeKwinWaylandBlur
            | LinuxBackdropProtocol::KdeX11BlurBehindRegion
            | LinuxBackdropProtocol::CompositorRuleBlur => (true, true, BackdropOutcome::Applied),
        };
        Self {
            #[cfg(test)]
            display_server,
            #[cfg(test)]
            compositor,
            #[cfg(test)]
            protocol,
            transparent_surface,
            blur_region_requested,
            #[cfg(test)]
            dark_window_variant,
            #[cfg(test)]
            fallback_background: input.config.fallback_background,
            outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compositor_and_display_server_detection_handles_wayland_x11_and_headless() {
        let hyprland = LinuxEnvSnapshot {
            wayland_display: Some("wayland-1"),
            hyprland_instance_signature: Some("abc123"),
            xdg_current_desktop: Some("Hyprland"),
            ..Default::default()
        };
        assert_eq!(
            LinuxDisplayServer::from(&hyprland),
            LinuxDisplayServer::Wayland
        );
        assert_eq!(LinuxCompositor::from(&hyprland), LinuxCompositor::Hyprland);

        let sway = LinuxEnvSnapshot {
            wayland_display: Some("wayland-0"),
            swaysock: Some("/run/user/1000/sway-ipc.sock"),
            ..Default::default()
        };
        assert_eq!(LinuxDisplayServer::from(&sway), LinuxDisplayServer::Wayland);
        assert_eq!(LinuxCompositor::from(&sway), LinuxCompositor::Sway);

        let gnome = LinuxEnvSnapshot {
            wayland_display: Some("wayland-0"),
            xdg_current_desktop: Some("ubuntu:GNOME"),
            ..Default::default()
        };
        assert_eq!(LinuxCompositor::from(&gnome), LinuxCompositor::Gnome);

        let kde_x11 = LinuxEnvSnapshot {
            display: Some(":0"),
            xdg_session_type: Some("x11"),
            kde_full_session: Some("true"),
            ..Default::default()
        };
        assert_eq!(LinuxDisplayServer::from(&kde_x11), LinuxDisplayServer::X11);
        assert_eq!(LinuxCompositor::from(&kde_x11), LinuxCompositor::KdePlasma);

        let headless = LinuxEnvSnapshot::default();
        assert_eq!(
            LinuxDisplayServer::from(&headless),
            LinuxDisplayServer::Headless
        );
        assert_eq!(LinuxCompositor::from(&headless), LinuxCompositor::Unknown);
    }

    #[test]
    fn backdrop_protocol_prefers_ext_background_effect_then_kde_hyprland_else_solid() {
        let cases = [
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-0"),
                    xdg_current_desktop: Some("ubuntu:GNOME"),
                    advertised_ext_background_effect: true,
                    ..Default::default()
                },
                WindowGlassStyle::Acrylic,
                LinuxBackdropProtocol::ExtBackgroundEffectV1,
                true,
                BackdropOutcome::Applied,
            ),
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-0"),
                    xdg_current_desktop: Some("KDE"),
                    ..Default::default()
                },
                WindowGlassStyle::Mica,
                LinuxBackdropProtocol::KdeKwinWaylandBlur,
                true,
                BackdropOutcome::Applied,
            ),
            (
                LinuxEnvSnapshot {
                    display: Some(":0"),
                    xdg_current_desktop: Some("KDE"),
                    ..Default::default()
                },
                WindowGlassStyle::Mica,
                LinuxBackdropProtocol::KdeX11BlurBehindRegion,
                true,
                BackdropOutcome::Applied,
            ),
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-1"),
                    hyprland_instance_signature: Some("sig"),
                    ..Default::default()
                },
                WindowGlassStyle::Acrylic,
                LinuxBackdropProtocol::CompositorRuleBlur,
                true,
                BackdropOutcome::Applied,
            ),
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-0"),
                    xdg_current_desktop: Some("ubuntu:GNOME"),
                    ..Default::default()
                },
                WindowGlassStyle::Mica,
                LinuxBackdropProtocol::SolidOpaque,
                false,
                BackdropOutcome::SolidFallback,
            ),
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-0"),
                    swaysock: Some("/run/user/1000/sway.sock"),
                    ..Default::default()
                },
                WindowGlassStyle::Mica,
                LinuxBackdropProtocol::SolidOpaque,
                false,
                BackdropOutcome::SolidFallback,
            ),
            (
                LinuxEnvSnapshot {
                    wayland_display: Some("wayland-0"),
                    xdg_current_desktop: Some("KDE"),
                    ..Default::default()
                },
                WindowGlassStyle::None,
                LinuxBackdropProtocol::SolidOpaque,
                false,
                BackdropOutcome::SolidFallback,
            ),
        ];
        for (env, style, protocol, transparent, outcome) in cases {
            let plan = LinuxBackdropPlan::from(LinuxBackdropInput {
                config: WindowBackdropConfig {
                    style,
                    appearance: WindowAppearance::Dark,
                    ..Default::default()
                },
                env,
                config_appearance: SystemAppearance::Unknown,
            });
            assert_eq!(plan.protocol, protocol);
            assert_eq!(plan.transparent_surface, transparent);
            assert_eq!(plan.blur_region_requested, transparent);
            assert_eq!(plan.outcome, outcome);
        }
    }

    #[test]
    fn system_appearance_falls_back_to_config_and_drives_dark_window_variant() {
        let light_plan = LinuxBackdropPlan::from(LinuxBackdropInput {
            config: WindowBackdropConfig {
                style: WindowGlassStyle::Mica,
                appearance: WindowAppearance::System,
                fallback_background: SurfaceRgb {
                    r: 245,
                    g: 245,
                    b: 247,
                },
                ..Default::default()
            },
            env: LinuxEnvSnapshot {
                wayland_display: Some("wayland-0"),
                xdg_current_desktop: Some("GNOME"),
                ..Default::default()
            },
            config_appearance: SystemAppearance::Light,
        });
        assert!(!light_plan.dark_window_variant);
        assert_eq!(
            light_plan.fallback_background,
            SurfaceRgb {
                r: 245,
                g: 245,
                b: 247,
            }
        );
        assert_eq!(light_plan.outcome, BackdropOutcome::SolidFallback);

        let env_overrides_config = LinuxBackdropPlan::from(LinuxBackdropInput {
            config: WindowBackdropConfig {
                appearance: WindowAppearance::System,
                ..Default::default()
            },
            env: LinuxEnvSnapshot {
                gtk_theme: Some("Adwaita-dark"),
                ..Default::default()
            },
            config_appearance: SystemAppearance::Light,
        });
        assert!(env_overrides_config.dark_window_variant);
    }
}
