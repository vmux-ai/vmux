use std::path::PathBuf;

use bevy_ecs::prelude::MessageWriter;
use vmux_api::space::{
    SpaceAttachRequest, SpaceCreateRequest, SpaceDeleteRequest, SpaceRenameRequest,
};
use vmux_setting::SettingsSaveRequest;
use vmux_shell::space::SpaceId;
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
        let spaces = &ui.spaces.spaces;
        let find_space = |q: &str| {
            spaces
                .iter()
                .find(|s| s.id.eq_ignore_ascii_case(q) || s.name.eq_ignore_ascii_case(q))
        };
        let webview = projection.layout_entity();
        match cmd {
            TuiPromptCommand::NewSpace { name, dir } => {
                if let Some(raw_dir) = dir {
                    let active_dir = projection.active_project_dir(&boot.cwd);
                    let resolved = PathBuf::from(PromptPathResolver(&active_dir, &raw_dir));
                    if !resolved.is_dir() {
                        return Err(format!("Directory not found: {}", resolved.display()));
                    }
                    let space_id = SpaceId::from(name.as_str()).0;
                    if !space_id.is_empty() {
                        let project = SpaceProject::at(resolved.to_string_lossy().into_owned());
                        let remember: Box<dyn FnOnce(&mut SpaceConfig) -> bool> =
                            SpaceProjectRecord { space_id, project }.into();
                        remember(space_config);
                        settings_saves.write(SettingsSaveRequest);
                    }
                }
                if let Some(page) = webview {
                    let payload = SpaceCreateRequest { name };
                    self.commands.trigger(vmux_ecs::UiEvent { page, payload });
                }
            }
            TuiPromptCommand::RenameSpace { name } => {
                let space = spaces
                    .iter()
                    .find(|s| s.is_active)
                    .ok_or("No active space")?;
                if let Some(page) = webview {
                    let space_id = space.id.clone();
                    let payload = SpaceRenameRequest { space_id, name };
                    self.commands.trigger(vmux_ecs::UiEvent { page, payload });
                }
            }
            TuiPromptCommand::DeleteSpace { target } => {
                let space = target
                    .as_deref()
                    .map_or_else(|| spaces.iter().find(|s| s.is_active), find_space)
                    .ok_or("Space not found")?;
                if spaces.len() <= 1 {
                    return Err("Cannot delete the last space".into());
                }
                if let Some(page) = webview {
                    let payload = SpaceDeleteRequest {
                        space_id: space.id.clone(),
                    };
                    self.commands.trigger(vmux_ecs::UiEvent { page, payload });
                }
            }
            TuiPromptCommand::SwitchSpace { target } => {
                let space =
                    find_space(&target).ok_or_else(|| format!("Space not found: {target}"))?;
                if let Some(page) = webview {
                    let payload = SpaceAttachRequest {
                        space_id: space.id.clone(),
                    };
                    self.commands.trigger(vmux_ecs::UiEvent { page, payload });
                }
            }
            _ => {}
        }
        Ok(())
    }
}
