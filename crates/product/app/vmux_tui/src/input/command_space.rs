use std::path::Path;

use bevy_ecs::prelude::MessageWriter;
use vmux_api::space::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceRenameRequest,
};
use vmux_layout::space::SpaceId;
use vmux_setting::SettingsSaveRequest;
use vmux_space::{SpaceConfig, SpaceProject, SpaceProjectRecord};

use crate::session::TuiModals;
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::{PromptPathResolver, TuiPromptCommand};

impl TuiModals<'_, '_> {
    pub(super) fn run_space(
        &mut self,
        projection: &LayoutProjection,
        cmd: TuiPromptCommand,
        boot: &BootConfig,
        space_config: &mut SpaceConfig,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
    ) -> Result<(), String> {
        let ui = projection.layout_ui().unwrap_or_default();
        let webview = projection.layout_entity();
        match cmd {
            TuiPromptCommand::NewSpace { name, dir } => {
                if let Some(raw_dir) = dir {
                    let active_dir = projection.active_project_dir(&boot.cwd);
                    remember_space_project(
                        &active_dir,
                        &raw_dir,
                        &name,
                        space_config,
                        settings_saves,
                    )?;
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
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: SpaceDeleteRequest {
                            space_id: space.id.clone(),
                        },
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

fn remember_space_project(
    active_dir: &Path,
    raw_dir: &str,
    name: &str,
    space_config: &mut SpaceConfig,
    settings_saves: &mut MessageWriter<SettingsSaveRequest>,
) -> Result<(), String> {
    let resolved = PromptPathResolver(active_dir).expand(raw_dir);
    if !resolved.is_dir() {
        return Err(format!("Directory not found: {}", resolved.display()));
    }
    let id = SpaceId::from(name).0;
    if !id.is_empty() {
        SpaceProjectRecord {
            space_id: id,
            project: SpaceProject::at(resolved.to_string_lossy().into_owned()),
        }
        .remember_into(space_config);
        settings_saves.write(SettingsSaveRequest);
    }
    Ok(())
}
