use std::path::PathBuf;

use bevy_ecs::prelude::{Entity, Has, MessageWriter, Query, Single, With};
use bevy_ecs::system::SystemParam;
use serde_json::Value;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::space::{ProjectActivateRequest, ProjectForgetRequest};
use vmux_api::terminal_keys::SendKeysInput;
use vmux_command::CommandInvocation;
use vmux_layout::pane::SynchronizePanes;
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{SettingsDocument, SettingsPatch, SettingsRegistry, SettingsSaveRequest};
use vmux_space::SpaceConfig;
use vmux_terminal::ProcessExited;
use vmux_transport::ServiceRequest;

use crate::session::{CommandPromptHistory, TuiDisplay, TuiModals};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection};

use super::command_options::{PasteBufferSummary, PromptOptionsExec, SettingsJsonPath};
use super::command_parse::{PromptPathResolver, TuiPromptCommand};

struct TargetTerminals(Vec<(Entity, ProcessId)>);

impl From<(&LayoutProjection<'_, '_>, bool)> for TargetTerminals {
    fn from((projection, synced): (&LayoutProjection<'_, '_>, bool)) -> Self {
        if !synced {
            return Self(projection.focused_terminal().into_iter().collect());
        }
        let Some(tab) = projection.active_tab() else {
            return Self(Vec::new());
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
        Self(result)
    }
}

struct RespawnCheck;

impl
    TryFrom<(
        &LayoutProjection<'_, '_>,
        &Query<'_, '_, (), With<ProcessExited>>,
        bool,
    )> for RespawnCheck
{
    type Error = String;

    fn try_from(
        (projection, exited, kill): (
            &LayoutProjection<'_, '_>,
            &Query<'_, '_, (), With<ProcessExited>>,
            bool,
        ),
    ) -> Result<Self, String> {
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
        if pid.is_some() && !exited.contains(terminal) && !kill {
            return Err("Pane is still running; pass -k to kill and respawn".into());
        }
        Ok(Self)
    }
}

#[derive(SystemParam)]
struct PromptSettingsExec<'w, 's> {
    layout_settings: Query<'w, 's, &'static LayoutSettings>,
    settings_registries: Query<'w, 's, &'static SettingsRegistry>,
    settings_documents: Query<'w, 's, &'static mut SettingsDocument>,
}

impl PromptSettingsExec<'_, '_> {
    fn set_option(
        &mut self,
        path: String,
        value: String,
        saves: &mut MessageWriter<SettingsSaveRequest>,
    ) -> Result<Option<String>, String> {
        let Some(registry) = self.settings_registries.iter().next() else {
            return Err("settings registry unavailable".to_string());
        };
        let Some(mut document) = self.settings_documents.iter_mut().next() else {
            return Err("settings unavailable".to_string());
        };
        let value = serde_json::from_str::<Value>(&value).unwrap_or_else(|_| Value::String(value));
        SettingsPatch {
            path,
            value,
            from_agent: false,
        }
        .apply(registry, &mut document)?;
        saves.write(SettingsSaveRequest);
        Ok(None)
    }

    fn show_options(&self, path: Option<&str>) -> Result<Option<String>, String> {
        match path {
            None => {
                let default_settings = LayoutSettings::default();
                let layout = self
                    .layout_settings
                    .iter()
                    .next()
                    .unwrap_or(&default_settings);
                Ok(Some(format!(
                    "layout.pane.gap={} · layout.pane.focus_follows_mouse={}",
                    layout.pane.gap, layout.pane.focus_follows_mouse
                )))
            }
            Some(path) => {
                let values = self
                    .settings_documents
                    .iter()
                    .next()
                    .map(|doc| doc.values.clone())
                    .unwrap_or_default();
                let root = Value::Object(values);
                Ok(Some(SettingsJsonPath(&root).format_lookup(path)?))
            }
        }
    }
}

#[derive(SystemParam)]
pub(crate) struct PromptExecContext<'w, 's> {
    pub(crate) history: Single<'w, 's, &'static mut CommandPromptHistory>,
    pub(crate) options: PromptOptionsExec<'w, 's>,
    synced: Query<'w, 's, Has<SynchronizePanes>>,
    exited_terminals: Query<'w, 's, (), With<ProcessExited>>,
    settings: PromptSettingsExec<'w, 's>,
}

impl PromptExecContext<'_, '_> {
    pub(super) fn execute(
        &mut self,
        modals: &mut TuiModals,
        projection: &LayoutProjection,
        cmd: TuiPromptCommand,
        display: &mut TuiDisplay,
        boot: &BootConfig,
        space_config: &mut SpaceConfig,
        (saves, cmds, reqs): (
            &mut MessageWriter<SettingsSaveRequest>,
            &mut MessageWriter<CommandInvocation>,
            &mut MessageWriter<ServiceRequest>,
        ),
    ) -> Result<Option<String>, String> {
        match cmd {
            TuiPromptCommand::NewSpace { .. }
            | TuiPromptCommand::RenameSpace { .. }
            | TuiPromptCommand::DeleteSpace { .. }
            | TuiPromptCommand::SwitchSpace { .. } => modals
                .run_space(projection, cmd, boot, space_config, saves)
                .map(|()| None),
            TuiPromptCommand::PipePane { path } => {
                self.options.pipe_pane(projection, boot, path, cmds)
            }
            TuiPromptCommand::RespawnPane { kill } => {
                RespawnCheck::try_from((projection, &self.exited_terminals, kill))?;
                cmds.write(CommandInvocation::new(Entity::PLACEHOLDER, "respawn_pane"));
                Ok(None)
            }
            TuiPromptCommand::SynchronizePanes { state } => {
                let cur = projection
                    .active_tab()
                    .is_some_and(|t| self.synced.get(t).unwrap_or(false));
                let next = state.unwrap_or(!cur);
                if next != cur {
                    cmds.write(CommandInvocation::new(
                        Entity::PLACEHOLDER,
                        "synchronize_panes",
                    ));
                }
                Ok(Some(format!(
                    "synchronize-panes: {}",
                    if next { "on" } else { "off" }
                )))
            }
            TuiPromptCommand::ListKeys => Ok(Some(self.options.list_keys())),
            TuiPromptCommand::SetOption { path, value } => {
                self.settings.set_option(path, value, saves)
            }
            TuiPromptCommand::ShowOptions { path } => self.settings.show_options(path.as_deref()),
            TuiPromptCommand::CapturePane { print } => self.options.capture_pane(projection, print),
            TuiPromptCommand::SendKeys { keys, literal, hex } => {
                let input = SendKeysInput {
                    tokens: &keys,
                    literal,
                    hex,
                };
                self.send_bytes(projection, Vec::<u8>::try_from(input)?, reqs)
            }
            TuiPromptCommand::ListBuffers => Ok(Some(
                PasteBufferSummary(&self.options.buffers.entries).format(),
            )),
            TuiPromptCommand::PasteBuffer { index } => {
                let data = PasteBufferSummary(&self.options.buffers.entries).bytes_at(index)?;
                self.send_bytes(projection, data, reqs)
            }
            action => modals
                .run_action(projection, action, display, boot, cmds, reqs)
                .map(|()| None),
        }
    }

    fn send_bytes(
        &self,
        projection: &LayoutProjection,
        data: Vec<u8>,
        reqs: &mut MessageWriter<ServiceRequest>,
    ) -> Result<Option<String>, String> {
        if data.is_empty() {
            return Ok(None);
        }
        let synced = projection
            .active_tab()
            .is_some_and(|t| self.synced.get(t).unwrap_or(false));
        let targets = TargetTerminals::from((projection, synced)).0;
        if targets.is_empty() {
            return Err("No active terminal pane".into());
        }
        for (_, process_id) in targets {
            reqs.write(ServiceRequest(ClientMessage::ProcessInput {
                process_id,
                data: data.clone(),
            }));
        }
        Ok(None)
    }
}

impl TuiModals<'_, '_> {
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
