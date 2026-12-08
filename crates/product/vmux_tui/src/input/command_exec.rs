use std::path::PathBuf;

use bevy::prelude::{Commands, Entity, MessageWriter, ResMut};
use bevy_cef::prelude::UiInput;
use vmux_api::protocol::ClientMessage;
use vmux_api::space::{
    ProjectActivateRequest, ProjectForgetRequest, SpaceAttachRequest, SpaceCreateRequest,
    SpaceDeleteRequest, SpaceRenameRequest,
};
use vmux_command::CommandInvocation;
use vmux_ecs::event::TermScrollEvent;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::space::SpaceId;
use vmux_setting::{AppSettings, SettingsSaveRequest, SpaceProject};

use crate::session::TuiDisplay;
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection, TerminalScrollTop};

use super::command_parse::{PromptPathResolver, TuiPromptCommand};

pub(super) struct PromptSpaceExec<'a, 'w, 's, 'pw, 'ps> {
    pub(super) commands: &'a mut Commands<'w, 's>,
    pub(super) projection: &'a LayoutProjection<'pw, 'ps>,
}

impl PromptSpaceExec<'_, '_, '_, '_, '_> {
    pub(super) fn run(
        &mut self,
        cmd: TuiPromptCommand,
        boot: &BootConfig,
        app_settings: &mut ResMut<AppSettings>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
    ) -> Result<(), String> {
        let ui = self.projection.layout_ui().unwrap_or_default();
        let active_dir = self.projection.active_project_dir(&boot.cwd);
        let resolver = PromptPathResolver(&active_dir);
        let webview = self.projection.layout_entity();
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
                    self.commands.trigger(UiInput {
                        webview,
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
                    self.commands.trigger(UiInput {
                        webview,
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
                    self.commands.trigger(UiInput {
                        webview,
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
                if let Some(webview) = webview {
                    self.commands.trigger(UiInput {
                        webview,
                        payload: SpaceAttachRequest {
                            space_id: space.id.clone(),
                        },
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) struct PromptActionExec<'a, 'w, 's, 'pw, 'ps> {
    pub(super) commands: &'a mut Commands<'w, 's>,
    pub(super) projection: &'a LayoutProjection<'pw, 'ps>,
}

impl PromptActionExec<'_, '_, '_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn run(
        &mut self,
        cmd: TuiPromptCommand,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Result<(), String> {
        let ui = self.projection.layout_ui().unwrap_or_default();
        let active_dir = self.projection.active_project_dir(&boot.cwd);
        let resolver = PromptPathResolver(&active_dir);
        let webview = self.projection.layout_entity();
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
                    self.commands.trigger(UiInput {
                        webview,
                        payload: ProjectActivateRequest {
                            path: path_str.clone(),
                            branch: String::new(),
                            checkout: String::new(),
                            pane_id: None,
                        },
                    });
                }
                self.cd_focused(path_str, service_requests);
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
                    self.commands.trigger(UiInput {
                        webview,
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
                self.cd_focused(target.to_string_lossy().into_owned(), service_requests);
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

    fn cd_focused(&mut self, path: String, service_requests: &mut MessageWriter<ServiceRequest>) {
        if let Some((terminal, pid)) = self.projection.focused_terminal() {
            if self.projection.terminal_scroll_top(terminal).is_some() {
                let total = self.projection.terminal_total_rows(terminal).unwrap_or(0);
                self.commands.entity(terminal).remove::<TerminalScrollTop>();
                self.commands.trigger(UiInput {
                    webview: terminal,
                    payload: TermScrollEvent {
                        top_row: total,
                        follow: true,
                    },
                });
            }
            service_requests.write(ServiceRequest(ClientMessage::ChangeProcessDirectory {
                process_id: pid,
                cwd: self.projection.terminal_cwd(terminal),
                path,
            }));
        }
    }
}
