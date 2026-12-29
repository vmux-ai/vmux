use std::path::{Path, PathBuf};

use vmux_ecs::UiEvent;
use vmux_setting::event::{SettingsEditRequest, SettingsFilterRequest, SettingsRequest};

use crate::navigator::{FileNavigator, NavigatorMode};
use crate::platform::HomeDir;
use crate::session::{TuiDisplay, TuiModals};
use crate::settings::SettingsMutation;
use crate::theme::{ThemePreset, ThemeStore};
use crate::world::{BootConfig, LayoutProjection};

struct SettingPickerStart(PathBuf);

impl From<(&str, &Path, &LayoutProjection<'_, '_>)> for SettingPickerStart {
    fn from((current, cwd, projection): (&str, &Path, &LayoutProjection<'_, '_>)) -> Self {
        Self(match current.strip_prefix("~/") {
            _ if current.is_empty() => projection.active_project_dir(cwd),
            Some(rest) => HomeDir::from(()).0.join(rest),
            None => PathBuf::from(current),
        })
    }
}

impl TuiModals<'_, '_> {
    pub(super) fn apply_settings_mutation(
        &mut self,
        mutation: SettingsMutation,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        projection: &LayoutProjection,
    ) {
        let webview = self.ensure_settings_entity();
        match mutation {
            SettingsMutation::Update { path, value } => {
                if path.ends_with(".color_scheme")
                    && let Some(preset) = value.as_str().and_then(ThemePreset::parse)
                {
                    display.theme = preset;
                    display.explicit_theme = true;
                    let _ = ThemeStore::save(preset);
                } else if path == "appearance.mode" {
                    display.explicit_theme = false;
                }
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: SettingsRequest {
                        path,
                        value: value.into(),
                    },
                });
            }
            SettingsMutation::Edit { path, draft } => self.commands.trigger(UiEvent {
                page: webview,
                payload: SettingsEditRequest { path, draft },
            }),
            SettingsMutation::Filter { query } => self.commands.trigger(UiEvent {
                page: webview,
                payload: SettingsFilterRequest { query },
            }),
            SettingsMutation::OpenPathPicker { path, current } => {
                let start =
                    SettingPickerStart::from((current.as_str(), boot.cwd.as_path(), projection)).0;
                self.commands.spawn(FileNavigator::from((
                    start,
                    NavigatorMode::PickSettingPath { setting_path: path },
                )));
            }
        }
    }
}
