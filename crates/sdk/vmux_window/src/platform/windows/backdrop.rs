use vmux_page::PageAppearance;

use super::super::{
    BackdropOutcome, SurfaceRgb, SystemAppearance, WindowBackdropConfig, WindowCornerStyle,
    WindowGlassStyle,
};

#[allow(dead_code)]
pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1: u32 = 19;
#[allow(dead_code)]
pub(crate) const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
#[allow(dead_code)]
pub(crate) const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
#[allow(dead_code)]
pub(crate) const DWMWA_CAPTION_COLOR: u32 = 35;
#[allow(dead_code)]
pub(crate) const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
#[allow(dead_code)]
pub(crate) const DWMWA_MICA_EFFECT_LEGACY: u32 = 1029;

#[allow(dead_code)]
pub(crate) const DWMSBT_AUTO: u32 = 0;
#[allow(dead_code)]
pub(crate) const DWMSBT_NONE: u32 = 1;
#[allow(dead_code)]
pub(crate) const DWMSBT_MAINWINDOW: u32 = 2;
#[allow(dead_code)]
pub(crate) const DWMSBT_TRANSIENTWINDOW: u32 = 3;
#[allow(dead_code)]
pub(crate) const DWMSBT_TABBEDWINDOW: u32 = 4;

#[allow(dead_code)]
pub(crate) const DWMWCP_DEFAULT: u32 = 0;
#[allow(dead_code)]
pub(crate) const DWMWCP_DONOTROUND: u32 = 1;
#[allow(dead_code)]
pub(crate) const DWMWCP_ROUND: u32 = 2;
#[allow(dead_code)]
pub(crate) const DWMWCP_ROUNDSMALL: u32 = 3;

#[allow(dead_code)]
pub(crate) const WIN10_DARK_MODE_PRE_20H1_BUILD: u32 = 17_763;
#[allow(dead_code)]
pub(crate) const WIN10_DARK_MODE_BUILD: u32 = 19_041;
#[allow(dead_code)]
pub(crate) const WIN11_INITIAL_BUILD: u32 = 22_000;
#[allow(dead_code)]
pub(crate) const WIN11_22H2_BUILD: u32 = 22_621;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorRef(pub u32);

impl From<SurfaceRgb> for ColorRef {
    fn from(rgb: SurfaceRgb) -> Self {
        Self((u32::from(rgb.b) << 16) | (u32::from(rgb.g) << 8) | u32::from(rgb.r))
    }
}

impl From<[f32; 3]> for ColorRef {
    fn from(srgb: [f32; 3]) -> Self {
        Self::from(SurfaceRgb::from(srgb))
    }
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DwmMargins {
    pub cx_left_width: i32,
    pub cx_right_width: i32,
    pub cy_top_height: i32,
    pub cy_bottom_height: i32,
}

#[allow(dead_code)]
impl DwmMargins {
    pub(crate) const SHEET_OF_GLASS: Self = Self {
        cx_left_width: -1,
        cx_right_width: -1,
        cy_top_height: -1,
        cy_bottom_height: -1,
    };
    pub(crate) const STANDARD: Self = Self {
        cx_left_width: 0,
        cx_right_width: 0,
        cy_top_height: 0,
        cy_bottom_height: 0,
    };
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct WindowsBuild(pub u32);

#[allow(dead_code)]
impl WindowsBuild {
    pub(crate) const fn supports_dark_mode_legacy(self) -> bool {
        self.0 >= WIN10_DARK_MODE_PRE_20H1_BUILD
    }

    pub(crate) const fn supports_dark_mode(self) -> bool {
        self.0 >= WIN10_DARK_MODE_BUILD
    }

    pub(crate) const fn supports_win11_chrome(self) -> bool {
        self.0 >= WIN11_INITIAL_BUILD
    }

    pub(crate) const fn supports_system_backdrop_type(self) -> bool {
        self.0 >= WIN11_22H2_BUILD
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AppsUseLightTheme(pub u32);

impl From<AppsUseLightTheme> for SystemAppearance {
    fn from(value: AppsUseLightTheme) -> Self {
        if value.0 == 0 {
            Self::Dark
        } else {
            Self::Light
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DwmAttributeCall {
    pub attribute: u32,
    pub value: u32,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowsBackdropInput {
    pub config: WindowBackdropConfig,
    pub build: WindowsBuild,
    pub system_appearance: SystemAppearance,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DwmBackdropPlan {
    pub dark_mode: Option<DwmAttributeCall>,
    pub corner_preference: Option<DwmAttributeCall>,
    pub caption_color: Option<DwmAttributeCall>,
    pub system_backdrop: Option<DwmAttributeCall>,
    pub frame_margins: DwmMargins,
    pub fallback_color: Option<ColorRef>,
    pub outcome: BackdropOutcome,
}

impl From<WindowsBackdropInput> for DwmBackdropPlan {
    fn from(input: WindowsBackdropInput) -> Self {
        let dark = match input.config.appearance {
            PageAppearance::Dark => true,
            PageAppearance::Light => false,
            PageAppearance::System => !matches!(input.system_appearance, SystemAppearance::Light),
        };
        let dark_mode = if input.build.supports_dark_mode() {
            Some(DwmAttributeCall {
                attribute: DWMWA_USE_IMMERSIVE_DARK_MODE,
                value: u32::from(dark),
            })
        } else if input.build.supports_dark_mode_legacy() {
            Some(DwmAttributeCall {
                attribute: DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1,
                value: u32::from(dark),
            })
        } else {
            None
        };
        let corner_preference = input.build.supports_win11_chrome().then(|| {
            let value = match input.config.corners {
                WindowCornerStyle::Default => DWMWCP_DEFAULT,
                WindowCornerStyle::Square => DWMWCP_DONOTROUND,
                WindowCornerStyle::Round => DWMWCP_ROUND,
                WindowCornerStyle::RoundSmall => DWMWCP_ROUNDSMALL,
            };
            DwmAttributeCall {
                attribute: DWMWA_WINDOW_CORNER_PREFERENCE,
                value,
            }
        });
        let solid = ColorRef::from(input.config.fallback_background);
        let (system_backdrop, fallback_color, outcome) = match input.config.style {
            WindowGlassStyle::None => {
                let attr = if input.build.supports_system_backdrop_type() {
                    Some(DwmAttributeCall {
                        attribute: DWMWA_SYSTEMBACKDROP_TYPE,
                        value: DWMSBT_NONE,
                    })
                } else if input.build.supports_win11_chrome() {
                    Some(DwmAttributeCall {
                        attribute: DWMWA_MICA_EFFECT_LEGACY,
                        value: 0,
                    })
                } else {
                    None
                };
                (attr, Some(solid), BackdropOutcome::SolidFallback)
            }
            WindowGlassStyle::Mica | WindowGlassStyle::Acrylic | WindowGlassStyle::Tabbed => {
                if input.build.supports_system_backdrop_type() {
                    let value = match input.config.style {
                        WindowGlassStyle::Mica => DWMSBT_MAINWINDOW,
                        WindowGlassStyle::Acrylic => DWMSBT_TRANSIENTWINDOW,
                        WindowGlassStyle::Tabbed => DWMSBT_TABBEDWINDOW,
                        WindowGlassStyle::None => DWMSBT_NONE,
                    };
                    (
                        Some(DwmAttributeCall {
                            attribute: DWMWA_SYSTEMBACKDROP_TYPE,
                            value,
                        }),
                        None,
                        BackdropOutcome::Applied,
                    )
                } else if input.build.supports_win11_chrome()
                    && matches!(
                        input.config.style,
                        WindowGlassStyle::Mica | WindowGlassStyle::Tabbed
                    )
                {
                    (
                        Some(DwmAttributeCall {
                            attribute: DWMWA_MICA_EFFECT_LEGACY,
                            value: 1,
                        }),
                        None,
                        BackdropOutcome::Applied,
                    )
                } else if input.build.supports_win11_chrome() {
                    (
                        Some(DwmAttributeCall {
                            attribute: DWMWA_MICA_EFFECT_LEGACY,
                            value: 0,
                        }),
                        Some(solid),
                        BackdropOutcome::SolidFallback,
                    )
                } else {
                    (None, Some(solid), BackdropOutcome::SolidFallback)
                }
            }
        };
        let caption_color = if input.build.supports_win11_chrome() {
            if let Some(rgb) = input.config.caption_color {
                Some(DwmAttributeCall {
                    attribute: DWMWA_CAPTION_COLOR,
                    value: ColorRef::from(rgb).0,
                })
            } else if outcome == BackdropOutcome::SolidFallback {
                Some(DwmAttributeCall {
                    attribute: DWMWA_CAPTION_COLOR,
                    value: solid.0,
                })
            } else {
                None
            }
        } else {
            None
        };
        let frame_margins = if input.config.frameless || outcome == BackdropOutcome::Applied {
            DwmMargins::SHEET_OF_GLASS
        } else {
            DwmMargins::STANDARD
        };
        Self {
            dark_mode,
            corner_preference,
            caption_color,
            system_backdrop,
            frame_margins,
            fallback_color,
            outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_encodes_bbggrr_order_from_rgb_and_srgb() {
        assert_eq!(
            ColorRef::from(SurfaceRgb {
                r: 0x12,
                g: 0x34,
                b: 0x56,
            }),
            ColorRef(0x0056_3412)
        );
        assert_eq!(
            ColorRef::from(SurfaceRgb {
                r: 0xFF,
                g: 0x00,
                b: 0x80,
            }),
            ColorRef(0x0080_00FF)
        );
        assert_eq!(ColorRef::from([1.0, 0.0, 0.5]), ColorRef(0x0080_00FF));
        assert_eq!(ColorRef::from([-0.5, 2.0, 0.0]), ColorRef(0x0000_FF00));
        assert_eq!(std::mem::size_of::<DwmMargins>(), 16);
    }

    #[test]
    fn win11_22h2_maps_mica_acrylic_tabbed_none_and_corners() {
        let cases = [
            (
                WindowGlassStyle::Mica,
                WindowCornerStyle::Round,
                DWMSBT_MAINWINDOW,
                DWMWCP_ROUND,
                BackdropOutcome::Applied,
                DwmMargins::SHEET_OF_GLASS,
                None,
            ),
            (
                WindowGlassStyle::Acrylic,
                WindowCornerStyle::RoundSmall,
                DWMSBT_TRANSIENTWINDOW,
                DWMWCP_ROUNDSMALL,
                BackdropOutcome::Applied,
                DwmMargins::SHEET_OF_GLASS,
                None,
            ),
            (
                WindowGlassStyle::Tabbed,
                WindowCornerStyle::Square,
                DWMSBT_TABBEDWINDOW,
                DWMWCP_DONOTROUND,
                BackdropOutcome::Applied,
                DwmMargins::SHEET_OF_GLASS,
                None,
            ),
            (
                WindowGlassStyle::None,
                WindowCornerStyle::Default,
                DWMSBT_NONE,
                DWMWCP_DEFAULT,
                BackdropOutcome::SolidFallback,
                DwmMargins::STANDARD,
                Some(ColorRef::from(SurfaceRgb::default())),
            ),
        ];
        for (style, corners, expected_backdrop, expected_corner, outcome, margins, fallback) in
            cases
        {
            let plan = DwmBackdropPlan::from(WindowsBackdropInput {
                config: WindowBackdropConfig {
                    style,
                    appearance: PageAppearance::Dark,
                    corners,
                    frameless: false,
                    caption_color: None,
                    fallback_background: SurfaceRgb::default(),
                },
                build: WindowsBuild(WIN11_22H2_BUILD),
                system_appearance: SystemAppearance::Light,
            });
            assert_eq!(
                plan.dark_mode,
                Some(DwmAttributeCall {
                    attribute: DWMWA_USE_IMMERSIVE_DARK_MODE,
                    value: 1,
                })
            );
            assert_eq!(
                plan.system_backdrop,
                Some(DwmAttributeCall {
                    attribute: DWMWA_SYSTEMBACKDROP_TYPE,
                    value: expected_backdrop,
                })
            );
            assert_eq!(
                plan.corner_preference,
                Some(DwmAttributeCall {
                    attribute: DWMWA_WINDOW_CORNER_PREFERENCE,
                    value: expected_corner,
                })
            );
            assert_eq!(plan.outcome, outcome);
            assert_eq!(plan.frame_margins, margins);
            assert_eq!(plan.fallback_color, fallback);
        }
    }

    #[test]
    fn win11_21h2_uses_legacy_mica_and_falls_back_for_acrylic() {
        let mica = DwmBackdropPlan::from(WindowsBackdropInput {
            config: WindowBackdropConfig {
                style: WindowGlassStyle::Mica,
                appearance: PageAppearance::Light,
                corners: WindowCornerStyle::Round,
                frameless: true,
                caption_color: Some(SurfaceRgb {
                    r: 0xF4,
                    g: 0xF4,
                    b: 0xF5,
                }),
                fallback_background: SurfaceRgb::default(),
            },
            build: WindowsBuild(WIN11_INITIAL_BUILD),
            system_appearance: SystemAppearance::Dark,
        });
        assert_eq!(
            mica.system_backdrop,
            Some(DwmAttributeCall {
                attribute: DWMWA_MICA_EFFECT_LEGACY,
                value: 1,
            })
        );
        assert_eq!(
            mica.caption_color,
            Some(DwmAttributeCall {
                attribute: DWMWA_CAPTION_COLOR,
                value: 0x00F5_F4F4,
            })
        );
        assert_eq!(mica.outcome, BackdropOutcome::Applied);
        assert_eq!(mica.frame_margins, DwmMargins::SHEET_OF_GLASS);

        let acrylic = DwmBackdropPlan::from(WindowsBackdropInput {
            config: WindowBackdropConfig {
                style: WindowGlassStyle::Acrylic,
                appearance: PageAppearance::System,
                corners: WindowCornerStyle::Round,
                frameless: false,
                caption_color: None,
                fallback_background: SurfaceRgb {
                    r: 0x10,
                    g: 0x20,
                    b: 0x30,
                },
            },
            build: WindowsBuild(22_000),
            system_appearance: SystemAppearance::Light,
        });
        assert_eq!(
            acrylic.system_backdrop,
            Some(DwmAttributeCall {
                attribute: DWMWA_MICA_EFFECT_LEGACY,
                value: 0,
            })
        );
        assert_eq!(
            acrylic.dark_mode,
            Some(DwmAttributeCall {
                attribute: DWMWA_USE_IMMERSIVE_DARK_MODE,
                value: 0,
            })
        );
        assert_eq!(acrylic.fallback_color, Some(ColorRef(0x0030_2010)));
        assert_eq!(
            acrylic.caption_color,
            Some(DwmAttributeCall {
                attribute: DWMWA_CAPTION_COLOR,
                value: 0x0030_2010,
            })
        );
        assert_eq!(acrylic.outcome, BackdropOutcome::SolidFallback);
    }

    #[test]
    fn win10_builds_select_correct_dark_mode_attr_and_solid_fallback() {
        let win10_20h1 = DwmBackdropPlan::from(WindowsBackdropInput {
            config: WindowBackdropConfig {
                style: WindowGlassStyle::Mica,
                appearance: PageAppearance::System,
                corners: WindowCornerStyle::Round,
                frameless: true,
                caption_color: None,
                fallback_background: SurfaceRgb {
                    r: 30,
                    g: 30,
                    b: 36,
                },
            },
            build: WindowsBuild(19_045),
            system_appearance: SystemAppearance::Unknown,
        });
        assert_eq!(
            win10_20h1.dark_mode,
            Some(DwmAttributeCall {
                attribute: DWMWA_USE_IMMERSIVE_DARK_MODE,
                value: 1,
            })
        );
        assert_eq!(win10_20h1.system_backdrop, None);
        assert_eq!(win10_20h1.corner_preference, None);
        assert_eq!(win10_20h1.caption_color, None);
        assert_eq!(win10_20h1.frame_margins, DwmMargins::SHEET_OF_GLASS);
        assert_eq!(win10_20h1.outcome, BackdropOutcome::SolidFallback);
        assert_eq!(
            win10_20h1.fallback_color,
            Some(ColorRef::from(SurfaceRgb {
                r: 30,
                g: 30,
                b: 36,
            }))
        );

        let win10_1809 = DwmBackdropPlan::from(WindowsBackdropInput {
            config: WindowBackdropConfig::default(),
            build: WindowsBuild(17_763),
            system_appearance: SystemAppearance::Dark,
        });
        assert_eq!(
            win10_1809.dark_mode,
            Some(DwmAttributeCall {
                attribute: DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1,
                value: 1,
            })
        );
        assert_eq!(win10_1809.outcome, BackdropOutcome::SolidFallback);

        let win10_old = DwmBackdropPlan::from(WindowsBackdropInput {
            config: WindowBackdropConfig::default(),
            build: WindowsBuild(16_299),
            system_appearance: SystemAppearance::Dark,
        });
        assert_eq!(win10_old.dark_mode, None);
        assert_eq!(win10_old.outcome, BackdropOutcome::SolidFallback);
    }

    #[test]
    fn registry_personalize_dword_maps_to_system_appearance() {
        assert_eq!(
            SystemAppearance::from(AppsUseLightTheme(0)),
            SystemAppearance::Dark
        );
        assert_eq!(
            SystemAppearance::from(AppsUseLightTheme(1)),
            SystemAppearance::Light
        );
    }
}
