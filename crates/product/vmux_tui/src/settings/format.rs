use crate::theme::Theme;

use super::{SettingsModal, SettingsRow};

pub(super) struct SettingsFormat {
    pub(super) theme: Theme,
}

impl SettingsFormat {
    pub(super) fn row_label(row: &SettingsRow) -> &str {
        match row {
            SettingsRow::Heading { label }
            | SettingsRow::Toggle { label, .. }
            | SettingsRow::Select { label, .. }
            | SettingsRow::ColorScheme { label, .. }
            | SettingsRow::Number { label, .. }
            | SettingsRow::Text { label, .. }
            | SettingsRow::ReadOnly { label, .. } => label.as_str(),
            SettingsRow::Binding { command, .. } => command.as_str(),
        }
    }

    pub(super) fn format_number(value: &str, integer: bool) -> String {
        if integer {
            return value.to_owned();
        }
        let Ok(parsed) = value.trim().parse::<f64>() else {
            return value.to_owned();
        };
        let rounded = (parsed * 100.0).round() / 100.0;
        let text = format!("{rounded:.2}");
        let trimmed = text.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() {
            "0".to_owned()
        } else {
            trimmed.to_owned()
        }
    }

    pub(super) fn is_editing(modal: &SettingsModal, path: &str) -> bool {
        modal
            .editing
            .as_ref()
            .is_some_and(|(edit_path, _)| edit_path == path)
    }

    pub(super) fn editing_value(modal: &SettingsModal, path: &str, fallback: &str) -> String {
        if let Some((edit_path, draft)) = &modal.editing
            && edit_path == path
        {
            return format!("{draft}▎");
        }
        fallback.to_owned()
    }

    pub(super) fn split_line(
        self,
        left: &str,
        right: &str,
        label_budget: usize,
        width: usize,
        selected: bool,
    ) -> String {
        let left_fit = Theme::truncate_ellipsis(left, label_budget.min(width));
        let left_w = Theme::display_width(&left_fit);
        let right_budget = width.saturating_sub(left_w + 3).max(1);
        let right_fit = Theme::truncate_ellipsis(right, right_budget);
        let right_w = Theme::display_width(&right_fit);
        let left_styled = if selected {
            self.theme.bold(&left_fit)
        } else {
            left_fit
        };
        let gap = width.saturating_sub(left_w + right_w + 1);
        format!("{left_styled}{}{right_fit} ", " ".repeat(gap.max(1)))
    }
}
