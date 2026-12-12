use std::path::PathBuf;

use vmux_ecs::UiEvent;
use vmux_setting::event::{SettingsEditRequest, SettingsFilterRequest, SettingsRequest};

use crate::driver::io::TuiFs;
use crate::navigator::{FileNavigator, NavigatorMode};
use crate::session::{TuiDisplay, TuiModals};
use crate::settings::SettingsMutation;
use crate::theme::{ThemePreset, ThemeStore};
use crate::world::{BootConfig, LayoutProjection};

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
            SettingsMutation::Edit { path, draft } => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: SettingsEditRequest { path, draft },
                });
            }
            SettingsMutation::Filter { query } => {
                self.commands.trigger(UiEvent {
                    page: webview,
                    payload: SettingsFilterRequest { query },
                });
            }
            SettingsMutation::OpenPathPicker { path, current } => {
                let start = if current.is_empty() {
                    projection.active_project_dir(&boot.cwd)
                } else if let Some(rest) = current.strip_prefix("~/") {
                    TuiFs::home_dir().join(rest)
                } else {
                    PathBuf::from(current)
                };
                self.commands.spawn(FileNavigator::open(
                    start,
                    NavigatorMode::PickSettingPath { setting_path: path },
                ));
            }
        }
    }
}
