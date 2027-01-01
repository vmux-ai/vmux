use crate::theme::{
    AnsiFgBgBold, AnsiMuted, FittedTitle, Palette, Rgb, Theme, ThemePreset, TruncatedText,
};

use super::{SettingsModal, SettingsRow};

pub(super) struct SettingsBadgeCanvas<'a> {
    pub(super) theme: Theme,
    pub(super) modal: &'a SettingsModal,
    pub(super) row: &'a SettingsRow,
    pub(super) budget: usize,
    pub(super) adjusting: bool,
}

impl From<SettingsBadgeCanvas<'_>> for String {
    fn from(canvas: SettingsBadgeCanvas<'_>) -> Self {
        let SettingsBadgeCanvas {
            theme,
            modal,
            row,
            budget,
            adjusting,
        } = canvas;
        let p = theme.palette;
        let fg_bold = |rgb: Rgb, text: &str| match theme.color {
            true => format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2),
            false => text.to_owned(),
        };
        let pill =
            |text: &str| String::from(AnsiFgBgBold(theme, p.bg, p.gold, &format!(" ◂ {text} ▸ ")));
        let muted = |s: &str| String::from(AnsiMuted(theme, s));
        let trunc = |s: &str, w| String::from(TruncatedText(s, w));
        let fit = |s: &str, w| String::from(FittedTitle(s, w));
        let badge = |color: Rgb, text: &str| {
            if adjusting {
                pill(text)
            } else {
                fg_bold(color, text)
            }
        };
        match row {
            SettingsRow::Heading { .. } => String::new(),
            SettingsRow::Toggle { value, .. } if *value => fg_bold(p.green, "[● On]"),
            SettingsRow::Toggle { .. } => muted("[○ Off]"),
            SettingsRow::Select { value, options, .. } => {
                let display = options
                    .iter()
                    .find(|opt| opt.value == *value)
                    .map_or(value.as_str(), |opt| opt.label.as_str());
                badge(p.cyan, &trunc(display, budget.saturating_sub(6)))
            }
            SettingsRow::ColorScheme { value, .. } => {
                let swatch = value
                    .parse::<ThemePreset>()
                    .ok()
                    .map_or_else(String::new, |preset| {
                        let sp = Palette::from(preset);
                        let mut dots = String::new();
                        for rgb in [sp.primary, sp.accent, sp.green] {
                            if theme.color {
                                dots.push_str(&format!(
                                    "\x1b[38;2;{};{};{}m●\x1b[0m",
                                    rgb.0, rgb.1, rgb.2
                                ));
                            } else {
                                dots.push('●');
                            }
                        }
                        format!("{dots} ")
                    });
                let fitted = trunc(value, budget.saturating_sub(12));
                format!("{swatch}{}", badge(p.accent, &fitted))
            }
            SettingsRow::Number { path, .. } => {
                let text = match &modal.editing {
                    Some((edit_path, draft)) if edit_path == path => format!("{draft}▎"),
                    _ => String::from(row),
                };
                badge(p.gold, &trunc(&text, budget.saturating_sub(6)))
            }
            SettingsRow::Text {
                path,
                value,
                placeholder,
                ..
            } => {
                let editing_here = modal.editing.as_ref().filter(|(p, _)| p == path);
                let shown = match editing_here {
                    Some((_, draft)) => format!("{draft}▎"),
                    None => value.clone(),
                };
                if shown.is_empty() {
                    let ph = placeholder.as_deref().unwrap_or("(empty)");
                    return muted(&trunc(ph, budget));
                }
                if editing_here.is_none() && <()>::try_from(row).is_ok() {
                    let fitted = fit(&shown, budget.saturating_sub(2));
                    return format!("{} {}", fg_bold(p.cyan, &fitted), muted("▸"));
                }
                let fitted = if shown.contains('/') {
                    fit(&shown, budget)
                } else {
                    trunc(&shown, budget)
                };
                fg_bold(p.fg, &fitted)
            }
            SettingsRow::ReadOnly { value, .. } => muted(&fit(value, budget)),
            SettingsRow::Binding { chord, .. } => fg_bold(p.gold, &trunc(chord, budget)),
        }
    }
}
