use std::path::Path;

#[cfg(test)]
use crate::settings::{TerminalSettings, TerminalTheme};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_api::service::RUN_OSC;
use vmux_contract::AgentPaneDirection;
use vmux_contract::agent::{AgentRequestBlocked, AgentRequestInput};
use vmux_ecs::LayoutSet;

use crate::TerminalReinputRequest;
use crate::launch::TerminalLaunch;
use allocation::AgentRunAllocationPlugin;
use dispatch::AgentRunDispatchPlugin;

mod allocation;
mod dispatch;
mod targeting;
#[cfg(test)]
mod tests;

#[vmux_api::contract(Copy, Eq)]
pub enum PlacementMode {
    Auto,
    Split,
    Stack,
}

#[vmux_api::agent]
pub struct AgentRun {
    #[serde(default)]
    pub anchor: Option<ProcessId>,
    pub command: String,
    pub direction: AgentPaneDirection,
    pub focus: bool,
    pub beside: Option<ProcessId>,
    pub mode: PlacementMode,
    pub terminal: Option<ProcessId>,
    #[serde(default)]
    pub target: Option<String>,
    pub done_marker: Option<String>,
}

#[vmux_api::agent]
pub struct AgentRunWithPlacementOverride(pub AgentRun);

pub(super) struct AgentRunPlugin;

impl Plugin for AgentRunPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AgentRequestInput>()
            .add_message::<AgentRequestBlocked>()
            .configure_sets(
                Update,
                LayoutSet::PlacementCommit.before(super::TerminalStackSpawnSet),
            )
            .add_plugins((AgentRunDispatchPlugin, AgentRunAllocationPlugin));
    }
}

pub(super) struct AgentRunShell<'a>(pub(super) &'a str);

impl From<(ProcessId, &str, &str, Option<&str>, bool)> for TerminalReinputRequest {
    fn from(
        (process_id, shell, command, token, set_pager): (ProcessId, &str, &str, Option<&str>, bool),
    ) -> Self {
        let line = match token {
            None => command.to_string(),
            Some(token) => {
                let base = Path::new(shell)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(shell);
                let pager = if !set_pager {
                    ""
                } else {
                    match base {
                        "nu" | "nushell" => {
                            "$env.GIT_PAGER = \"cat\"; $env.PAGER = \"cat\"; $env.LESS = \"FRX\"; "
                        }
                        "fish" => "set -gx GIT_PAGER cat; set -gx PAGER cat; set -gx LESS FRX; ",
                        _ => "export GIT_PAGER=cat PAGER=cat LESS=FRX; ",
                    }
                };
                let osc = RUN_OSC;
                let trimmed = command.trim_end_matches([' ', '\t']);
                let last_line = trimmed.rsplit('\n').next().unwrap_or(trimmed);
                let sep = if last_line.contains('#') || trimmed.contains('\n') {
                    "\n"
                } else if trimmed.is_empty() || trimmed.ends_with(';') || trimmed.ends_with('&') {
                    " "
                } else {
                    "; "
                };
                match base {
                    "nu" | "nushell" => format!(
                        "{pager}$env.LAST_EXIT_CODE = 0; let __vmux_status = try {{ {trimmed}{sep}$env.LAST_EXIT_CODE }} catch {{|error| $error.exit_code? | default 1 }}; print -rn $\"\\u{{1b}}]{osc};{token};($__vmux_status)\\u{{7}}\""
                    ),
                    "fish" => format!(
                        "{pager}{trimmed}{sep}set __vmux_status $status; printf '\\033]{osc};{token};%s\\007' $__vmux_status"
                    ),
                    _ => format!(
                        "{pager}{trimmed}{sep}__vmux_status=\"$?\"; printf '\\033]{osc};{token};%s\\007' \"$__vmux_status\""
                    ),
                }
            }
        };
        let mut data = line.into_bytes();
        data.push(b'\r');
        Self { process_id, data }
    }
}

impl From<(ProcessId, &TerminalLaunch, &str, Option<&str>, bool)> for TerminalReinputRequest {
    fn from(
        (process_id, launch, command, token, set_pager): (
            ProcessId,
            &TerminalLaunch,
            &str,
            Option<&str>,
            bool,
        ),
    ) -> Self {
        Self::from((
            process_id,
            launch.command.as_str(),
            command,
            token,
            set_pager,
        ))
    }
}

impl TryFrom<AgentRunShell<'_>> for () {
    type Error = String;

    fn try_from(shell: AgentRunShell<'_>) -> Result<Self, Self::Error> {
        if vmux_path::Executable::try_from(shell.0).ok().is_some() {
            Ok(())
        } else {
            Err(format!(
                "terminal shell not found or not executable: {}",
                shell.0
            ))
        }
    }
}

#[cfg(test)]
impl AgentRunShell<'_> {
    pub(super) fn command_with_marker(
        &self,
        command: &str,
        token: &str,
        set_pager: bool,
    ) -> String {
        let mut data = self.format_input(command, Some(token), set_pager);
        let _ = data.pop();
        String::from_utf8(data).unwrap()
    }

    pub(super) fn format_line(
        &self,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> String {
        let mut data = self.format_input(command, token, set_pager);
        let _ = data.pop();
        String::from_utf8(data).unwrap()
    }

    pub(super) fn format_input(
        &self,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> Vec<u8> {
        TerminalReinputRequest::from((ProcessId::default(), self.0, command, token, set_pager)).data
    }

    pub(super) fn reinput(
        process_id: ProcessId,
        launch: &TerminalLaunch,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> TerminalReinputRequest {
        TerminalReinputRequest::from((process_id, launch, command, token, set_pager))
    }

    pub(super) fn for_new_terminal(
        settings: &TerminalSettings,
        command: &str,
        token: Option<&str>,
    ) -> (String, Vec<u8>) {
        let shell = TerminalTheme::from((settings, settings.default_theme.as_str())).shell;
        let input = AgentRunShell(&shell).format_input(command, token, true);
        (shell, input)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        <()>::try_from(AgentRunShell(self.0))
    }
}

impl AgentRun {
    pub(super) const OVERRIDE_DISABLED: &'static str =
        "run placement overrides are disabled; omit mode, direction, and beside and retry";
}

#[cfg(test)]
impl AgentRun {
    fn validate_placement(
        &self,
        placement_override: bool,
        allow_override: bool,
    ) -> Result<(), &'static str> {
        let requested_override = placement_override
            || self.beside.is_some()
            || self.mode != PlacementMode::Auto
            || self.direction != AgentPaneDirection::Right;
        if requested_override && !allow_override {
            Err(Self::OVERRIDE_DISABLED)
        } else {
            Ok(())
        }
    }
}
