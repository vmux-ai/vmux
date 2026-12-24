use std::path::PathBuf;

use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Has, MessageWriter, Query, Res, ResMut, With};
use serde_json::Value;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::space::{ProjectActivateRequest, ProjectForgetRequest};
use vmux_command::CommandInvocation;
use vmux_ecs::service::ServiceRequest;
use vmux_layout::pane::SynchronizePanes;
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{SettingsDocument, SettingsPatch, SettingsRegistry, SettingsSaveRequest};
use vmux_space::SpaceConfig;
use vmux_terminal::ProcessExited;

use crate::session::{CommandPromptHistory, TuiDisplay, TuiModals};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection};

use super::command_options::{PasteBufferSummary, PromptOptionsExec, SettingsJsonPath};
use super::command_parse::{PromptPathResolver, TuiPromptCommand};

#[derive(SystemParam)]
pub(crate) struct PromptTerminalRouter<'w, 's> {
    synced: Query<'w, 's, Has<SynchronizePanes>>,
    exited_terminals: Query<'w, 's, (), With<ProcessExited>>,
}

impl PromptTerminalRouter<'_, '_> {
    pub(crate) fn is_synchronized(&self, projection: &LayoutProjection) -> bool {
        projection
            .active_tab()
            .is_some_and(|tab| self.synced.get(tab).unwrap_or(false))
    }

    pub(crate) fn respawn_pane(
        &self,
        projection: &LayoutProjection,
        kill: bool,
        invocations: &mut MessageWriter<CommandInvocation>,
    ) -> Result<Option<String>, String> {
        let tab = projection.active_tab().ok_or("No active terminal pane")?;
        let pane = projection
            .focused_pane_in(tab)
            .ok_or("No active terminal pane")?;
        let stack = projection
            .active_stack_of(pane)
            .ok_or("No active terminal pane")?;
        let terminal = projection
            .terminal_of(stack)
            .ok_or("No active terminal pane")?;
        let (pid, ..) = projection
            .terminals
            .get(terminal)
            .map_err(|_| "No active terminal pane")?;
        if pid.is_some() && !self.exited_terminals.contains(terminal) && !kill {
            return Err("Pane is still running; pass -k to kill and respawn".into());
        }
        invocations.write(CommandInvocation::new(Entity::PLACEHOLDER, "respawn_pane"));
        Ok(None)
    }

    fn active_tab_terminals(projection: &LayoutProjection) -> Vec<(Entity, ProcessId)> {
        let Some(tab) = projection.active_tab() else {
            return Vec::new();
        };
        let mut stack: Vec<Entity> = Vec::new();
        if let Ok(children) = projection.children.get(tab) {
            for &child in children.iter() {
                if projection.panes.contains(child) {
                    stack.push(child);
                }
            }
        }
        let mut result = Vec::new();
        while let Some(node) = stack.pop() {
            let is_split = projection
                .panes
                .get(node)
                .ok()
                .and_then(|(split, _, _)| split)
                .is_some();
            if is_split {
                if let Ok(children) = projection.children.get(node) {
                    for &child in children.iter().rev() {
                        if projection.panes.contains(child) {
                            stack.push(child);
                        }
                    }
                }
                continue;
            }
            if let Some(active_stack) = projection.active_stack_of(node)
                && let Some(terminal) = projection.terminal_of(active_stack)
                && let Ok((Some(pid), _, _, _, _, _)) = projection.terminals.get(terminal)
            {
                result.push((terminal, *pid));
            }
        }
        result
    }

    fn send_bytes(
        &self,
        projection: &LayoutProjection,
        data: Vec<u8>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Result<(), String> {
        if data.is_empty() {
            return Ok(());
        }
        let targets = if self.is_synchronized(projection) {
            Self::active_tab_terminals(projection)
        } else {
            projection.focused_terminal().into_iter().collect()
        };
        if targets.is_empty() {
            return Err("No active terminal pane".to_string());
        }
        for (_, pid) in targets {
            service_requests.write(ServiceRequest(ClientMessage::ProcessInput {
                process_id: pid,
                data: data.clone(),
            }));
        }
        Ok(())
    }
}

#[derive(SystemParam)]
pub(crate) struct PromptExecContext<'w, 's> {
    pub(crate) history: ResMut<'w, CommandPromptHistory>,
    pub(crate) options: PromptOptionsExec<'w, 's>,
    pub(crate) router: PromptTerminalRouter<'w, 's>,
    pub(crate) layout_settings: Res<'w, LayoutSettings>,
    pub(crate) settings_registry: Res<'w, SettingsRegistry>,
    pub(crate) settings_document: ResMut<'w, SettingsDocument>,
}

impl PromptExecContext<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn execute(
        &mut self,
        modals: &mut TuiModals,
        projection: &LayoutProjection,
        cmd: TuiPromptCommand,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        space_config: &mut ResMut<SpaceConfig>,
        settings_saves: &mut MessageWriter<SettingsSaveRequest>,
        command_invocations: &mut MessageWriter<CommandInvocation>,
        service_requests: &mut MessageWriter<ServiceRequest>,
    ) -> Result<Option<String>, String> {
        match cmd {
            TuiPromptCommand::NewSpace { .. }
            | TuiPromptCommand::RenameSpace { .. }
            | TuiPromptCommand::DeleteSpace { .. }
            | TuiPromptCommand::SwitchSpace { .. } => modals
                .run_space(projection, cmd, boot, space_config, settings_saves)
                .map(|()| None),
            TuiPromptCommand::PipePane { path } => {
                self.options
                    .pipe_pane(projection, boot, path, command_invocations)
            }
            TuiPromptCommand::RespawnPane { kill } => {
                self.router
                    .respawn_pane(projection, kill, command_invocations)
            }
            TuiPromptCommand::SynchronizePanes { state } => {
                let current = self.router.is_synchronized(projection);
                let next = state.unwrap_or(!current);
                if next != current {
                    command_invocations.write(CommandInvocation::new(
                        Entity::PLACEHOLDER,
                        "synchronize_panes",
                    ));
                }
                let label = if next { "on" } else { "off" };
                Ok(Some(format!("synchronize-panes: {label}")))
            }
            TuiPromptCommand::ListKeys => Ok(Some(self.options.list_keys())),
            TuiPromptCommand::SetOption { path, value } => {
                let value =
                    serde_json::from_str::<Value>(&value).unwrap_or_else(|_| Value::String(value));
                SettingsPatch {
                    path,
                    value,
                    from_agent: false,
                }
                .apply(&self.settings_registry, &mut self.settings_document)?;
                settings_saves.write(SettingsSaveRequest);
                Ok(None)
            }
            TuiPromptCommand::ShowOptions { path } => match path.as_deref() {
                None => Ok(Some(format!(
                    "layout.pane.gap={} · layout.pane.focus_follows_mouse={}",
                    self.layout_settings.pane.gap, self.layout_settings.pane.focus_follows_mouse
                ))),
                Some(path) => {
                    let root = Value::Object(self.settings_document.values.clone());
                    Ok(Some(SettingsJsonPath(&root).format_lookup(path)?))
                }
            },
            TuiPromptCommand::CapturePane { print } => self.options.capture_pane(projection, print),
            TuiPromptCommand::SendKeys { keys, literal, hex } => {
                let bytes = Vec::<u8>::try_from(vmux_api::terminal_keys::SendKeysInput {
                    tokens: &keys,
                    literal,
                    hex,
                })?;
                self.router
                    .send_bytes(projection, bytes, service_requests)
                    .map(|()| None)
            }
            TuiPromptCommand::ListBuffers => Ok(Some(
                PasteBufferSummary(&self.options.buffers.entries).format(),
            )),
            TuiPromptCommand::PasteBuffer { index } => {
                let bytes = PasteBufferSummary(&self.options.buffers.entries).bytes_at(index)?;
                self.router
                    .send_bytes(projection, bytes, service_requests)
                    .map(|()| None)
            }
            action => modals
                .run_action(
                    projection,
                    action,
                    display,
                    boot,
                    command_invocations,
                    service_requests,
                )
                .map(|()| None),
        }
    }
}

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
                if let Some(page) = webview {
                    let payload = ProjectForgetRequest {
                        path: found.path.clone(),
                    };
                    self.commands.trigger(vmux_ecs::UiEvent { page, payload });
                }
            }
            TuiPromptCommand::ChangeDir { path } => {
                let target = resolver.expand(&path);
                if !target.is_dir() {
                    return Err(format!("Directory not found: {}", target.display()));
                }
                let p = target.to_string_lossy().into_owned();
                self.cd_focused(projection, p, service_requests);
            }
            TuiPromptCommand::Theme(preset) => {
                display.theme = preset;
                display.explicit_theme = true;
                let _ = ThemeStore::save(preset);
            }
            TuiPromptCommand::Detach => display.exit = Some(Ok(())),
            other => {
                if let Ok(inv) = CommandInvocation::try_from(other) {
                    command_invocations.write(inv);
                }
            }
        }
        Ok(())
    }
}
