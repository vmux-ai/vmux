use bevy::prelude::{MessageWriter, ResMut};
use vmux_api::space::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceRenameRequest,
};
use vmux_layout::space::SpaceId;
use vmux_setting::{AppSettings, SettingsSaveRequest, SpaceProject};

use crate::session::TuiModals;
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::{PromptPathResolver, TuiPromptCommand};

impl TuiModals<'_, '_> {
    pub(super) fn run_space(
        &mut self,
        projection: &LayoutProjection,
        cmd: TuiPromptCommand,
        boot: &BootConfig,
        app_settings: &mut ResMut<AppSettings>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
    ) -> Result<(), String> {
        let ui = projection.layout_ui().unwrap_or_default();
        let active_dir = projection.active_project_dir(&boot.cwd);
        let resolver = PromptPathResolver(&active_dir);
        let webview = projection.layout_entity();
        match cmd {
            TuiPromptCommand::NewSpace { name, dir } => {
                if let Some(raw_dir) = dir {
                    let resolved = resolver.expand(&raw_dir);
                    if !resolved.is_dir() {
                        return Err(format!("Directory not found: {}", resolved.display()));
                    }
                    let id = SpaceId::normalized(&name).0;
                    if !id.is_empty() {
                        let path_str = resolved.to_string_lossy().into_owned();
                        let entry = app_settings.spaces.entry(id).or_default();
                        if !entry
                            .projects
                            .iter()
                            .any(|p| p.path == path_str || p.in_use() == path_str)
                        {
                            entry.projects.push(SpaceProject::at(path_str.clone()));
                        }
                        entry.active_project = Some(path_str);
                        settings_saves.write(SettingsSaveRequest);
                    }
                }
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceCreateRequest { name },
                    });
                }
            }
            TuiPromptCommand::RenameSpace { name } => {
                let space_id = ui
                    .spaces
                    .spaces
                    .iter()
                    .find(|s| s.is_active)
                    .map(|s| s.id.clone())
                    .ok_or_else(|| "No active space".to_string())?;
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceRenameRequest { space_id, name },
                    });
                }
            }
            TuiPromptCommand::DeleteSpace { target } => {
                let space =
                    match target {
                        Some(q) => ui.spaces.spaces.iter().find(|s| {
                            s.id.eq_ignore_ascii_case(&q) || s.name.eq_ignore_ascii_case(&q)
                        }),
                        None => ui.spaces.spaces.iter().find(|s| s.is_active),
                    }
                    .ok_or_else(|| "Space not found".to_string())?;
                if ui.spaces.spaces.len() <= 1 {
                    return Err("Cannot delete the last space".into());
                }
                let space_id = space.id.clone();
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceDeleteRequest { space_id },
                    });
                }
            }
            TuiPromptCommand::SwitchSpace { target } => {
                let space = ui
                    .spaces
                    .spaces
                    .iter()
                    .find(|s| {
                        s.id.eq_ignore_ascii_case(&target) || s.name.eq_ignore_ascii_case(&target)
                    })
                    .ok_or_else(|| format!("Space not found: {target}"))?;
                let space_id = space.id.clone();
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceAttachRequest { space_id },
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}
