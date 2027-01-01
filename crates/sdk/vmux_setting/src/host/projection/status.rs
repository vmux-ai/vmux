use vmux_i18n::{FormattedText, Locale, LocalizedText, TranslationValue};

use crate::event::UpdateCheckStatus;
use crate::state::{SettingsRenderField, SettingsRenderFieldKind};

pub(super) struct UpdateStatusField(pub(super) SettingsRenderField);

impl From<(&UpdateCheckStatus, &Locale)> for UpdateStatusField {
    fn from((status, locale): (&UpdateCheckStatus, &Locale)) -> Self {
        let (button_label, hint, disabled) = match status {
            UpdateCheckStatus::Idle => (
                String::from(LocalizedText(locale, "settings-check-updates")),
                String::from(LocalizedText(locale, "settings-check-updates-hint")),
                false,
            ),
            UpdateCheckStatus::Unavailable => (
                String::from(LocalizedText(locale, "settings-update-unavailable")),
                String::from(LocalizedText(locale, "settings-update-unavailable-hint")),
                true,
            ),
            UpdateCheckStatus::Checking => (
                String::from(LocalizedText(locale, "settings-update-checking")),
                String::from(LocalizedText(locale, "settings-update-checking-hint")),
                true,
            ),
            UpdateCheckStatus::UpToDate => (
                String::from(LocalizedText(locale, "settings-update-check-again")),
                String::from(LocalizedText(locale, "settings-update-current")),
                false,
            ),
            UpdateCheckStatus::Downloading { version } => (
                String::from(LocalizedText(locale, "settings-update-downloading")),
                String::from(FormattedText(
                    locale,
                    "settings-update-downloading-hint",
                    &[("version", TranslationValue::String(version))],
                )),
                true,
            ),
            UpdateCheckStatus::Installing { version } => (
                String::from(LocalizedText(locale, "settings-update-installing")),
                String::from(FormattedText(
                    locale,
                    "settings-update-installing-hint",
                    &[("version", TranslationValue::String(version))],
                )),
                true,
            ),
            UpdateCheckStatus::Ready { version } => (
                String::from(LocalizedText(locale, "settings-update-ready")),
                String::from(FormattedText(
                    locale,
                    "settings-update-ready-hint",
                    &[("version", TranslationValue::String(version))],
                )),
                true,
            ),
            UpdateCheckStatus::Failed => (
                String::from(LocalizedText(locale, "settings-update-try-again")),
                String::from(LocalizedText(locale, "settings-update-failed")),
                false,
            ),
        };
        Self(SettingsRenderField {
            path: "software-update".to_string(),
            label: String::from(LocalizedText(locale, "settings-software-update")),
            description: None,
            hint: Some(hint),
            error: None,
            is_modified: false,
            default_display: None,
            min: None,
            max: None,
            unit: None,
            kind: SettingsRenderFieldKind::UpdateCheck {
                button_label,
                disabled,
            },
        })
    }
}

pub(super) struct TitleLabel(pub(super) String);

impl From<&str> for TitleLabel {
    fn from(raw: &str) -> Self {
        let mut title = String::with_capacity(raw.len());
        let mut next_upper = true;
        for character in raw.chars() {
            if character == '_' || character == '-' {
                title.push(' ');
                next_upper = true;
            } else if next_upper {
                title.extend(character.to_uppercase());
                next_upper = false;
            } else {
                title.push(character);
            }
        }
        Self(title)
    }
}
