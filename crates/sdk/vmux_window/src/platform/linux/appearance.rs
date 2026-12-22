use super::super::SystemAppearance;
use super::backdrop::LinuxEnvSnapshot;

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThemeNameHint<'a>(pub &'a str);

impl From<ThemeNameHint<'_>> for SystemAppearance {
    fn from(hint: ThemeNameHint<'_>) -> Self {
        let trimmed = hint.0.trim();
        if trimmed.is_empty() {
            return Self::Unknown;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.ends_with(":dark")
            || lower.ends_with("-dark")
            || lower.ends_with("_dark")
            || lower == "dark"
            || lower.contains("breezedark")
            || lower.contains("dark")
        {
            return Self::Dark;
        }
        if lower.ends_with(":light")
            || lower.ends_with("-light")
            || lower.ends_with("_light")
            || lower == "light"
            || lower.contains("breezelight")
            || lower.contains("light")
        {
            return Self::Light;
        }
        Self::Unknown
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ColorFgBgHint<'a>(pub &'a str);

impl From<ColorFgBgHint<'_>> for SystemAppearance {
    fn from(hint: ColorFgBgHint<'_>) -> Self {
        let Some(last) = hint.0.trim().rsplit(';').next() else {
            return Self::Unknown;
        };
        let Ok(bg) = last.trim().parse::<u8>() else {
            return Self::Unknown;
        };
        match bg {
            0..=6 | 8 => Self::Dark,
            7 | 9..=15 => Self::Light,
            _ => Self::Unknown,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GtkSettingsIni<'a>(pub &'a str);

impl From<GtkSettingsIni<'_>> for SystemAppearance {
    fn from(ini: GtkSettingsIni<'_>) -> Self {
        let mut in_settings = false;
        let mut theme_fallback = Self::Unknown;
        for raw_line in ini.0.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(section) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                in_settings = section.trim().eq_ignore_ascii_case("Settings");
                continue;
            }
            if !in_settings {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            let value = value.trim();
            if key.eq_ignore_ascii_case("gtk-application-prefer-dark-theme") {
                if value == "1"
                    || value.eq_ignore_ascii_case("true")
                    || value.eq_ignore_ascii_case("yes")
                {
                    return Self::Dark;
                }
                if value == "0"
                    || value.eq_ignore_ascii_case("false")
                    || value.eq_ignore_ascii_case("no")
                {
                    theme_fallback = Self::Light;
                }
            } else if key.eq_ignore_ascii_case("gtk-theme-name") && theme_fallback == Self::Unknown
            {
                theme_fallback = Self::from(ThemeNameHint(value));
            }
        }
        theme_fallback
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KdeGlobalsIni<'a>(pub &'a str);

impl From<KdeGlobalsIni<'_>> for SystemAppearance {
    fn from(ini: KdeGlobalsIni<'_>) -> Self {
        let mut in_general = false;
        for raw_line in ini.0.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(section) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                in_general = section.trim().eq_ignore_ascii_case("General");
                continue;
            }
            if !in_general {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if key.trim().eq_ignore_ascii_case("ColorScheme") {
                return Self::from(ThemeNameHint(value));
            }
        }
        Self::Unknown
    }
}

impl From<&LinuxEnvSnapshot<'_>> for SystemAppearance {
    fn from(env: &LinuxEnvSnapshot<'_>) -> Self {
        if let Some(theme) = env.gtk_theme {
            let detected = Self::from(ThemeNameHint(theme));
            if detected != Self::Unknown {
                return detected;
            }
        }
        if let Some(qt_style) = env.qt_style_override {
            let detected = Self::from(ThemeNameHint(qt_style));
            if detected != Self::Unknown {
                return detected;
            }
        }
        if let Some(colorfgbg) = env.colorfgbg {
            let detected = Self::from(ColorFgBgHint(colorfgbg));
            if detected != Self::Unknown {
                return detected;
            }
        }
        Self::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_detection_resolves_gtk_theme_qt_colorfgbg_and_ini_files() {
        assert_eq!(
            SystemAppearance::from(&LinuxEnvSnapshot {
                gtk_theme: Some("Adwaita:dark"),
                ..Default::default()
            }),
            SystemAppearance::Dark
        );
        assert_eq!(
            SystemAppearance::from(&LinuxEnvSnapshot {
                gtk_theme: Some("Adwaita:light"),
                ..Default::default()
            }),
            SystemAppearance::Light
        );
        assert_eq!(
            SystemAppearance::from(&LinuxEnvSnapshot {
                qt_style_override: Some("BreezeDark"),
                ..Default::default()
            }),
            SystemAppearance::Dark
        );
        assert_eq!(
            SystemAppearance::from(&LinuxEnvSnapshot {
                colorfgbg: Some("15;0"),
                ..Default::default()
            }),
            SystemAppearance::Dark
        );
        assert_eq!(
            SystemAppearance::from(&LinuxEnvSnapshot {
                colorfgbg: Some("0;default;15"),
                ..Default::default()
            }),
            SystemAppearance::Light
        );

        let gtk_dark = "[Settings]\ngtk-application-prefer-dark-theme=1\ngtk-theme-name=Adwaita\n";
        assert_eq!(
            SystemAppearance::from(GtkSettingsIni(gtk_dark)),
            SystemAppearance::Dark
        );
        let gtk_light = "[Settings]\ngtk-application-prefer-dark-theme=false\n";
        assert_eq!(
            SystemAppearance::from(GtkSettingsIni(gtk_light)),
            SystemAppearance::Light
        );
        let kde_dark = "[General]\nColorScheme=BreezeDark\n";
        assert_eq!(
            SystemAppearance::from(KdeGlobalsIni(kde_dark)),
            SystemAppearance::Dark
        );
        let kde_light = "[General]\nColorScheme=BreezeLight\n";
        assert_eq!(
            SystemAppearance::from(KdeGlobalsIni(kde_light)),
            SystemAppearance::Light
        );
    }
}
