use crate::theme::{AnsiBold, DisplayWidth, Theme, TruncatedText};

use super::SettingsRow;

pub(super) struct SettingsFormat<'a> {
    pub(super) theme: Theme,
    pub(super) left: &'a str,
    pub(super) right: &'a str,
    pub(super) label_budget: usize,
    pub(super) width: usize,
    pub(super) selected: bool,
}

impl<'a> From<&'a SettingsRow> for &'a str {
    fn from(row: &'a SettingsRow) -> Self {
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
}

impl From<&SettingsRow> for String {
    fn from(row: &SettingsRow) -> Self {
        let SettingsRow::Number { value, integer, .. } = row else {
            return String::new();
        };
        if *integer {
            return value.clone();
        }
        let Ok(parsed) = value.trim().parse::<f64>() else {
            return value.clone();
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
}

impl From<SettingsFormat<'_>> for String {
    fn from(format: SettingsFormat<'_>) -> Self {
        let left_fit = String::from(TruncatedText(
            format.left,
            format.label_budget.min(format.width),
        ));
        let left_w = DisplayWidth::from(&left_fit).0;
        let right_budget = format.width.saturating_sub(left_w + 3).max(1);
        let right_fit = String::from(TruncatedText(format.right, right_budget));
        let right_w = DisplayWidth::from(&right_fit).0;
        let left_styled = if format.selected {
            String::from(AnsiBold(format.theme, &left_fit))
        } else {
            left_fit
        };
        let gap = format.width.saturating_sub(left_w + right_w + 1);
        format!("{left_styled}{}{right_fit} ", " ".repeat(gap.max(1)))
    }
}
