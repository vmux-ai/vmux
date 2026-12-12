use std::path::PathBuf;

use bevy::prelude::{Entity, MessageWriter};
use vmux_api::space::{ProjectActivateRequest, ProjectForgetRequest};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;

use crate::session::{TuiDisplay, TuiModals};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection};

use super::command_parse::{PromptPathResolver, TuiPromptCommand};

impl TuiModals<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run_action(
        &mut self,
        projection: &LayoutProjection,
        cmd: TuiPromptCommand,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Result<(), String> {
        let ui = projection.layout_ui().unwrap_or_default();
        let active_dir = projection.active_project_dir(&boot.cwd);
        let resolver = PromptPathResolver(&active_dir);
        let webview = projection.layout_entity();
        match cmd {
            TuiPromptCommand::ProjectAdd { path } => {
                let target_path = ui
                    .projects
                    .projects
                    .iter()
                    .find(|p| p.label.eq_ignore_ascii_case(&path) || p.path == path)
                    .map(|p| PathBuf::from(&p.display_path))
                    .unwrap_or_else(|| resolver.expand(&path));
                if !target_path.is_dir() {
                    return Err(format!("Directory not found: {}", target_path.display()));
                }
                let path_str = target_path.to_string_lossy().into_owned();
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: ProjectActivateRequest {
                            path: path_str.clone(),
                            branch: String::new(),
                            checkout: String::new(),
                            pane_id: None,
                        },
                    });
                }
                self.cd_focused(projection, path_str, service_requests);
            }
            TuiPromptCommand::ProjectRemove { target } => {
                let found = ui
                    .projects
                    .projects
                    .iter()
                    .find(|p| {
                        p.label.eq_ignore_ascii_case(&target)
                            || p.path == target
                            || p.display_path == target
                    })
                    .ok_or_else(|| format!("Project not found: {target}"))?;
                if let Some(webview) = webview {
                    self.commands.trigger(vmux_ecs::UiEvent {
                        page: webview,
                        payload: ProjectForgetRequest {
                            path: found.path.clone(),
                        },
                    });
                }
            }
            TuiPromptCommand::ChangeDir { path } => {
                let target = resolver.expand(&path);
                if !target.is_dir() {
                    return Err(format!("Directory not found: {}", target.display()));
                }
                let path_str = target.to_string_lossy().into_owned();
                self.cd_focused(projection, path_str, service_requests);
            }
            TuiPromptCommand::InvokeCommand(id) => {
                command_invocations.write(CommandInvocation::new(Entity::PLACEHOLDER, id));
            }
            TuiPromptCommand::Theme(preset) => {
                display.theme = preset;
                display.explicit_theme = true;
                let _ = ThemeStore::save(preset);
            }
            TuiPromptCommand::Detach => display.exit = Some(Ok(())),
            _ => {}
        }
        Ok(())
    }
}
