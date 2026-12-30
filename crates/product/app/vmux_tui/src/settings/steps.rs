use serde_json::json;

use crate::theme::ThemePreset;

use super::{SettingsMutation, SettingsRow};

pub(super) struct SettingsValueStep {
    pub(super) delta: isize,
}

impl TryFrom<(SettingsValueStep, &SettingsRow)> for SettingsMutation {
    type Error = ();

    fn try_from((step_val, row): (SettingsValueStep, &SettingsRow)) -> Result<Self, Self::Error> {
        match row {
            SettingsRow::Toggle { path, value, .. } => Ok(Self::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select {
                path,
                value,
                options,
                ..
            } => {
                if options.is_empty() {
                    return Err(());
                }
                let pos = options
                    .iter()
                    .position(|opt| opt.value == *value)
                    .unwrap_or(0) as isize;
                let next = (pos + step_val.delta).rem_euclid(options.len() as isize) as usize;
                Ok(Self::Update {
                    path: path.clone(),
                    value: json!(options[next].value),
                })
            }
            SettingsRow::ColorScheme { path, value, .. } => {
                let all = ThemePreset::ALL;
                let pos = all
                    .iter()
                    .position(|preset| preset.as_ref() == *value)
                    .unwrap_or(0) as isize;
                let next = (pos + step_val.delta).rem_euclid(all.len() as isize) as usize;
                Ok(Self::Update {
                    path: path.clone(),
                    value: json!(all[next].as_ref()),
                })
            }
            SettingsRow::Number {
                path,
                value,
                step,
                integer,
                min,
                max,
                ..
            } => {
                let parsed = value.trim().parse::<f64>().unwrap_or(0.0);
                let inc = if *step > 0.0 { *step } else { 1.0 };
                let next = (parsed + inc * (step_val.delta as f64)).max(min.unwrap_or(0.0));
                let next = max.map_or(next, |high| next.min(high));
                let val = if *integer {
                    json!(next.round() as i64)
                } else {
                    json!((next * 100.0).round() / 100.0)
                };
                Ok(Self::Update {
                    path: path.clone(),
                    value: val,
                })
            }
            _ => Err(()),
        }
    }
}
