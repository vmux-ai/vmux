use crate::theme::{Theme, ThemePreset};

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
        let theme = canvas.theme;
        let modal = canvas.modal;
        let row = canvas.row;
        let budget = canvas.budget;
        let adjusting = canvas.adjusting;
        let p = theme.palette();
        match row {
            SettingsRow::Heading { .. } => String::new(),
            SettingsRow::Toggle { value, .. } => {
                if *value {
                    theme.fg_bold(p.green, "[● On]")
                } else {
                    theme.muted("[○ Off]")
                }
            }
            SettingsRow::Select { value, options, .. } => {
                let display = options
                    .iter()
                    .find(|opt| opt.value == *value)
                    .map(|opt| opt.label.as_str())
                    .unwrap_or(value.as_str());
                let fitted = Theme::truncate_ellipsis(display, budget.saturating_sub(6));
                if adjusting {
                    theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "))
                } else {
                    theme.fg_bold(p.cyan, &fitted)
                }
            }
            SettingsRow::ColorScheme { value, .. } => {
                let swatch = ThemePreset::parse(value)
                    .map(|preset| format!("{} ", theme.swatches(preset)))
                    .unwrap_or_default();
                let fitted = Theme::truncate_ellipsis(value, budget.saturating_sub(12));
                if adjusting {
                    let pill = theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "));
                    format!("{swatch}{pill}")
                } else {
                    format!("{swatch}{}", theme.fg_bold(p.accent, &fitted))
                }
            }
            SettingsRow::Number { path, .. } => {
                let text = match &modal.editing {
                    Some((edit_path, draft)) if edit_path == path => format!("{draft}▎"),
                    _ => String::from(row),
                };
                let fitted = Theme::truncate_ellipsis(&text, budget.saturating_sub(6));
                if adjusting {
                    theme.fg_bg_bold(p.bg, p.gold, &format!(" ◂ {fitted} ▸ "))
                } else {
                    theme.fg_bold(p.gold, &fitted)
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
                    return format!("{} {}", theme.fg_bold(p.cyan, &fitted), theme.muted("▸"));
                }
                let fitted = if shown.contains('/') {
                    Theme::fit_title(&shown, budget)
                } else {
                    Theme::truncate_ellipsis(&shown, budget)
                };
                theme.fg_bold(p.fg, &fitted)
            }
            SettingsRow::ReadOnly { value, .. } => theme.muted(&Theme::fit_title(value, budget)),
            SettingsRow::Binding { chord, .. } => {
                theme.fg_bold(p.gold, &Theme::truncate_ellipsis(chord, budget))
            }
        }
    }
}
