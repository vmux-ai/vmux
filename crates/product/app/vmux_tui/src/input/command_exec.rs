use std::path::PathBuf;

use bevy_ecs::prelude::{Entity, Has, MessageWriter, Query, Single, With};
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::{ClientMessage, ProcessId};
use vmux_api::space::{ProjectActivateRequest, ProjectForgetRequest};
use vmux_api::terminal_keys::SendKeysInput;
use vmux_command::{CommandDefinition, CommandInvocation, Keymap};
use vmux_layout::pane::SynchronizePanes;
use vmux_layout::settings::LayoutSettings;
use vmux_setting::{SettingsDocument, SettingsRegistry, SettingsSaveRequest};
use vmux_space::SpaceConfig;
use vmux_terminal::ProcessExited;
use vmux_transport::ServiceRequest;

use crate::session::{CommandPromptHistory, TuiDisplay, TuiModals, TuiPasteBuffers};
use crate::theme::ThemeStore;
use crate::world::{BootConfig, LayoutProjection};

use super::command_options::{
    AppliedSettingPatch, CapturedPaneOutput, FormattedSettingOptions, KeyBindingsListing,
    PasteBufferBytes, PasteBufferSummary, PipePaneCommand,
};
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

struct TerminalInputBatch(Vec<ServiceRequest>);

impl
    TryFrom<(
        &LayoutProjection<'_, '_>,
        &Query<'_, '_, Has<SynchronizePanes>>,
        Vec<u8>,
    )> for TerminalInputBatch
{
    type Error = String;

    fn try_from(
        (projection, synced, data): (
            &LayoutProjection<'_, '_>,
            &Query<'_, '_, Has<SynchronizePanes>>,
            Vec<u8>,
        ),
    ) -> Result<Self, String> {
        if data.is_empty() {
            return Ok(Self(Vec::new()));
        }
        let is_synced = projection
            .active_tab()
            .is_some_and(|t| synced.get(t).unwrap_or(false));
        let targets = TargetTerminals::from((projection, is_synced)).0;
        if targets.is_empty() {
            return Err("No active terminal pane".into());
        }
        let requests = targets
            .into_iter()
            .map(|(_, process_id)| {
                ServiceRequest(ClientMessage::ProcessInput {
                    process_id,
                    data: data.clone(),
                })
            })
            .collect();
        Ok(Self(requests))
    }
}

#[derive(SystemParam)]
pub(crate) struct PromptExecContext<'w, 's> {
    pub(crate) history: Single<'w, 's, &'static mut CommandPromptHistory>,
    buffers: Single<'w, 's, &'static mut TuiPasteBuffers>,
    definitions: Query<'w, 's, &'static CommandDefinition>,
    keymaps: Query<'w, 's, &'static Keymap>,
    synced: Query<'w, 's, Has<SynchronizePanes>>,
    exited_terminals: Query<'w, 's, (), With<ProcessExited>>,
    layout_settings: Query<'w, 's, &'static LayoutSettings>,
    settings_registries: Query<'w, 's, &'static SettingsRegistry>,
    settings_documents: Query<'w, 's, &'static mut SettingsDocument>,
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
                let pipe = PipePaneCommand::try_from((projection, boot, path))?;
                cmds.write(pipe.invocation);
                Ok(Some(pipe.notice))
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
            TuiPromptCommand::ListKeys => Ok(Some(
                KeyBindingsListing::from((
                    &self.keymaps,
                    &self.definitions,
                    &mut self.buffers.entries,
                ))
                .notice,
            )),
            TuiPromptCommand::SetOption { path, value } => {
                AppliedSettingPatch::try_from((
                    &self.settings_registries,
                    &mut self.settings_documents,
                    path,
                    value,
                ))?;
                saves.write(SettingsSaveRequest);
                Ok(None)
            }
            TuiPromptCommand::ShowOptions { path } => Ok(Some(
                FormattedSettingOptions::try_from((
                    &self.layout_settings,
                    &self.settings_documents,
                    path.as_deref(),
                ))?
                .0,
            )),
            TuiPromptCommand::CapturePane { print } => Ok(Some(
                CapturedPaneOutput::try_from((projection, print, &mut self.buffers.entries))?.0,
            )),
            TuiPromptCommand::SendKeys { keys, literal, hex } => {
                let data = Vec::<u8>::try_from(SendKeysInput {
                    tokens: &keys,
                    literal,
                    hex,
                })?;
                reqs.write_batch(TerminalInputBatch::try_from((projection, &self.synced, data))?.0);
                Ok(None)
            }
            TuiPromptCommand::ListBuffers => Ok(Some(
                PasteBufferSummary::from(self.buffers.entries.as_slice()).0,
            )),
            TuiPromptCommand::PasteBuffer { index } => {
                let data = PasteBufferBytes::try_from((self.buffers.entries.as_slice(), index))?.0;
                reqs.write_batch(TerminalInputBatch::try_from((projection, &self.synced, data))?.0);
                Ok(None)
            }
            action => modals
                .run_action(projection, action, display, boot, cmds, reqs)
                .map(|()| None),
        }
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
        let webview = projection.layout_entity();
        match cmd {
            TuiPromptCommand::ProjectAdd { path } => {
                let target_path = ui
                    .projects
                    .projects
                    .iter()
                    .find(|p| p.label.eq_ignore_ascii_case(&path) || p.path == path)
                    .map(|p| PathBuf::from(&p.display_path))
                    .unwrap_or_else(|| PathBuf::from(PromptPathResolver(&active_dir, &path)));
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
                let target = PathBuf::from(PromptPathResolver(&active_dir, &path));
                if !target.is_dir() {
                    return Err(format!("Directory not found: {}", target.display()));
                }
                let p = target.to_string_lossy().into_owned();
                self.cd_focused(projection, p, service_requests);
            }
            TuiPromptCommand::Theme(preset) => {
                display.theme = preset;
                display.explicit_theme = true;
                let _ = <()>::try_from(ThemeStore::from(preset));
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
