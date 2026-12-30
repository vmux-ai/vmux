use vmux_ui::i18n::{Locale, TranslationValue};

use crate::event::UpdateCheckStatus;
use crate::state::{SettingsRenderField, SettingsRenderFieldKind};

pub(super) struct UpdateStatusField(pub(super) SettingsRenderField);

impl From<(&UpdateCheckStatus, &Locale)> for UpdateStatusField {
    fn from((status, locale): (&UpdateCheckStatus, &Locale)) -> Self {
        let (button_label, hint, disabled) = match status {
            UpdateCheckStatus::Idle => (
                locale.translate("settings-check-updates"),
                locale.translate("settings-check-updates-hint"),
                false,
            ),
            UpdateCheckStatus::Unavailable => (
                locale.translate("settings-update-unavailable"),
                locale.translate("settings-update-unavailable-hint"),
                true,
            ),
            UpdateCheckStatus::Checking => (
                locale.translate("settings-update-checking"),
                locale.translate("settings-update-checking-hint"),
                true,
            ),
            UpdateCheckStatus::UpToDate => (
                locale.translate("settings-update-check-again"),
                locale.translate("settings-update-current"),
                false,
            ),
            UpdateCheckStatus::Downloading { version } => (
                locale.translate("settings-update-downloading"),
                locale.translate_with(
                    "settings-update-downloading-hint",
                    &[("version", TranslationValue::String(version))],
                ),
                true,
            ),
            UpdateCheckStatus::Installing { version } => (
                locale.translate("settings-update-installing"),
                locale.translate_with(
                    "settings-update-installing-hint",
                    &[("version", TranslationValue::String(version))],
                ),
                true,
            ),
            UpdateCheckStatus::Ready { version } => (
                locale.translate("settings-update-ready"),
                locale.translate_with(
                    "settings-update-ready-hint",
                    &[("version", TranslationValue::String(version))],
                ),
                true,
            ),
            UpdateCheckStatus::Failed => (
                locale.translate("settings-update-try-again"),
                locale.translate("settings-update-failed"),
                false,
            ),
        };
        Self(SettingsRenderField {
            path: "software-update".to_string(),
            label: locale.translate("settings-software-update"),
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
