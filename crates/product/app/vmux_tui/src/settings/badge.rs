use crate::theme::{Rgb, Theme, ThemePreset};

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
        let p = theme.palette();
        let fg_bold = |rgb: Rgb, text: &str| match theme.color {
            true => format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2),
            false => text.to_owned(),
        };
        let pill = |text: &str| theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {text} ▸ "));
        match row {
            SettingsRow::Heading { .. } => String::new(),
            SettingsRow::Toggle { value, .. } if *value => fg_bold(p.green, "[● On]"),
            SettingsRow::Toggle { .. } => theme.muted("[○ Off]"),
            SettingsRow::Select { value, options, .. } => {
                let display = options
                    .iter()
                    .find(|opt| opt.value == *value)
                    .map_or(value.as_str(), |opt| opt.label.as_str());
                let fitted = Theme::truncate_ellipsis(display, budget.saturating_sub(6));
                if adjusting {
                    pill(&fitted)
                } else {
                    fg_bold(p.cyan, &fitted)
                }
            }
            SettingsRow::ColorScheme { value, .. } => {
                let swatch = ThemePreset::parse(value).map_or_else(String::new, |preset| {
                    let sp = preset.palette();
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
                let fitted = Theme::truncate_ellipsis(value, budget.saturating_sub(12));
                let tail = if adjusting {
                    pill(&fitted)
                } else {
                    fg_bold(p.accent, &fitted)
                };
                format!("{swatch}{tail}")
            }
            SettingsRow::Number { path, .. } => {
                let text = match &modal.editing {
                    Some((edit_path, draft)) if edit_path == path => format!("{draft}▎"),
                    _ => String::from(row),
                };
                let fitted = Theme::truncate_ellipsis(&text, budget.saturating_sub(6));
                if adjusting {
                    pill(&fitted)
                } else {
                    fg_bold(p.gold, &fitted)
                }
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
                    return theme.muted(&Theme::truncate_ellipsis(ph, budget));
                }
                if editing_here.is_none() && <()>::try_from(row).is_ok() {
                    let fitted = Theme::fit_title(&shown, budget.saturating_sub(2));
                    return format!("{} {}", fg_bold(p.cyan, &fitted), theme.muted("▸"));
                }
                let fitted = if shown.contains('/') {
                    Theme::fit_title(&shown, budget)
                } else {
                    Theme::truncate_ellipsis(&shown, budget)
                };
                fg_bold(p.fg, &fitted)
            }
            SettingsRow::ReadOnly { value, .. } => theme.muted(&Theme::fit_title(value, budget)),
            SettingsRow::Binding { chord, .. } => {
                fg_bold(p.gold, &Theme::truncate_ellipsis(chord, budget))
            }
        }
    }
}
