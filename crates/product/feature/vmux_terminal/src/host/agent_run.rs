use std::path::Path;

use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_api::service::RUN_OSC;
use vmux_ecs::agent::{AgentRequestBlocked, AgentRequestInput};
use vmux_layout::AgentPaneDirection;
use vmux_layout::placement::{PlacementCommitSet, PlacementPlugin};
use vmux_setting::AppSettings;

use crate::launch::TerminalLaunch;
use crate::{TerminalReinputRequest, TerminalStackSpawnRequest};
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
    pub anchor: ProcessId,
    pub command: String,
    pub direction: AgentPaneDirection,
    pub focus: bool,
    pub beside: Option<ProcessId>,
    pub mode: PlacementMode,
    pub terminal: Option<ProcessId>,
    pub done_marker: Option<String>,
}

#[vmux_api::agent]
pub struct AgentRunWithPlacementOverride(pub AgentRun);

pub(super) struct AgentRunPlugin;

impl Plugin for AgentRunPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<vmux_ecs::agent::AgentRequestDispatchPlugin>() {
            app.add_plugins(vmux_ecs::agent::AgentRequestDispatchPlugin);
        }
        if !app.is_plugin_added::<PlacementPlugin>() {
            app.add_plugins(PlacementPlugin);
        }
        app.add_message::<AgentRequestInput>()
            .add_message::<AgentRequestBlocked>()
            .configure_sets(
                Update,
                PlacementCommitSet.before(super::TerminalStackSpawnSet),
            )
            .add_plugins((AgentRunDispatchPlugin, AgentRunAllocationPlugin));
    }
}

impl TerminalStackSpawnRequest {
    fn append_input(
        &mut self,
        desired_cwd: &Path,
        command: &str,
        marker: Option<&str>,
    ) -> Option<ProcessId> {
        let process_id = self.process_id?;
        let shell = self.shell.as_deref()?;
        let request_cwd = self.cwd.as_deref()?.canonicalize().ok()?;
        let desired_cwd = desired_cwd.canonicalize().ok()?;
        if request_cwd != desired_cwd {
            return None;
        }
        let data = Self::format_input(shell, command, marker, false);
        match &mut self.pending_input {
            Some(input) => input.extend(data),
            None => self.pending_input = Some(data),
        }
        Some(process_id)
    }

    fn pager_prefix(base: &str, set_pager: bool) -> &'static str {
        if !set_pager {
            return "";
        }
        match base {
            "nu" | "nushell" => {
                "$env.GIT_PAGER = \"cat\"; $env.PAGER = \"cat\"; $env.LESS = \"FRX\"; "
            }
            "fish" => "set -gx GIT_PAGER cat; set -gx PAGER cat; set -gx LESS FRX; ",
            _ => "export GIT_PAGER=cat PAGER=cat LESS=FRX; ",
        }
    }

    fn command_with_marker(shell: &str, command: &str, token: &str, set_pager: bool) -> String {
        let base = Path::new(shell)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(shell);
        let pager = Self::pager_prefix(base, set_pager);
        let osc = RUN_OSC;
        match base {
            "nu" | "nushell" => format!(
                "{pager}$env.LAST_EXIT_CODE = 0; let __vmux_status = try {{ {command}; $env.LAST_EXIT_CODE }} catch {{|error| $error.exit_code? | default 1 }}; print -rn $\"\\u{{1b}}]{osc};{token};($__vmux_status)\\u{{7}}\""
            ),
            "fish" => format!(
                "{pager}{command}; set __vmux_status $status; printf '\\033]{osc};{token};%s\\007' $__vmux_status"
            ),
            _ => format!(
                "{pager}{command}; __vmux_status=\"$?\"; printf '\\033]{osc};{token};%s\\007' \"$__vmux_status\""
            ),
        }
    }

    fn format_line(shell: &str, command: &str, token: Option<&str>, set_pager: bool) -> String {
        match token {
            Some(token) => Self::command_with_marker(shell, command, token, set_pager),
            None => command.to_string(),
        }
    }

    fn format_input(shell: &str, command: &str, token: Option<&str>, set_pager: bool) -> Vec<u8> {
        let mut data = Self::format_line(shell, command, token, set_pager).into_bytes();
        data.push(b'\r');
        data
    }

    fn reinput(
        process_id: ProcessId,
        launch: &TerminalLaunch,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> TerminalReinputRequest {
        TerminalReinputRequest {
            process_id,
            data: Self::format_input(&launch.command, command, token, set_pager),
        }
    }

    fn for_new_terminal(
        settings: &AppSettings,
        command: &str,
        token: Option<&str>,
    ) -> (String, Vec<u8>) {
        let shell = settings.shell();
        let input = Self::format_input(&shell, command, token, true);
        (shell, input)
    }

    fn validate_shell(shell: &str) -> Result<(), String> {
        if vmux_path::Executable::find(shell).is_some() {
            Ok(())
        } else {
            Err(format!(
                "terminal shell not found or not executable: {shell}"
            ))
        }
    }
}

impl AgentRun {
    const OVERRIDE_DISABLED: &'static str =
        "run placement overrides are disabled; omit mode, direction, and beside and retry";

    fn validate_placement(
        &self,
        placement_override: bool,
        settings: &AppSettings,
    ) -> Result<(), &'static str> {
        let requested_override = placement_override
            || self.beside.is_some()
            || self.mode != PlacementMode::Auto
            || self.direction != AgentPaneDirection::Right;
        if requested_override && !settings.agent.allow_run_placement_override {
            Err(Self::OVERRIDE_DISABLED)
        } else {
            Ok(())
        }
    }
}
