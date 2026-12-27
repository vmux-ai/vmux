use crate::theme::{Theme, ThemePreset};

use super::activate::SettingsRowActivator;
use super::format::SettingsFormat;
use super::{SettingsModal, SettingsRow};

pub(super) struct SettingsBadgeCanvas {
    pub(super) theme: Theme,
}

impl SettingsBadgeCanvas {
    pub(super) fn row_badge(
        self,
        modal: &SettingsModal,
        row: &SettingsRow,
        budget: usize,
        adjusting: bool,
    ) -> String {
        let theme = self.theme;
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
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                let text = if SettingsFormat::is_editing(modal, path) {
                    SettingsFormat::editing_value(modal, path, value)
                } else {
                    SettingsFormat::format_number(value, *integer)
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
                let shown = SettingsFormat::editing_value(modal, path, value);
                if shown.is_empty() {
                    let ph = placeholder.as_deref().unwrap_or("(empty)");
                    return theme.muted(&Theme::truncate_ellipsis(ph, budget));
                }
                if !SettingsFormat::is_editing(modal, path)
                    && SettingsRowActivator::is_path_field(path, value)
                {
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
