use std::path::Path;

use crate::settings::{TerminalSettings, TerminalTheme};
use bevy::prelude::*;
use vmux_api::protocol::ProcessId;
use vmux_api::service::RUN_OSC;
use vmux_ecs::AgentPaneDirection;
use vmux_ecs::agent::{AgentRequestBlocked, AgentRequestInput};
use vmux_layout::placement::{PlacementCommitSet, PlacementPlugin};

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

pub(super) struct PendingSpawnInput<'a>(pub(super) &'a mut TerminalStackSpawnRequest);

impl PendingSpawnInput<'_> {
    pub(super) fn append(
        &mut self,
        desired_cwd: &Path,
        command: &str,
        marker: Option<&str>,
    ) -> Option<ProcessId> {
        let process_id = self.0.process_id?;
        let shell = self.0.shell.as_deref()?;
        let request_cwd = self.0.cwd.as_deref()?.canonicalize().ok()?;
        let desired_cwd = desired_cwd.canonicalize().ok()?;
        if request_cwd != desired_cwd {
            return None;
        }
        let data = AgentRunShell(shell).format_input(command, marker, false);
        match &mut self.0.pending_input {
            Some(input) => input.extend(data),
            None => self.0.pending_input = Some(data),
        }
        Some(process_id)
    }
}

pub(super) struct AgentRunShell<'a>(pub(super) &'a str);

impl AgentRunShell<'_> {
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

    pub(super) fn command_with_marker(
        &self,
        command: &str,
        token: &str,
        set_pager: bool,
    ) -> String {
        let base = Path::new(self.0)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(self.0);
        let pager = Self::pager_prefix(base, set_pager);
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

    pub(super) fn format_line(
        &self,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> String {
        match token {
            Some(token) => self.command_with_marker(command, token, set_pager),
            None => command.to_string(),
        }
    }

    pub(super) fn format_input(
        &self,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> Vec<u8> {
        let mut data = self.format_line(command, token, set_pager).into_bytes();
        data.push(b'\r');
        data
    }

    pub(super) fn reinput(
        process_id: ProcessId,
        launch: &TerminalLaunch,
        command: &str,
        token: Option<&str>,
        set_pager: bool,
    ) -> TerminalReinputRequest {
        TerminalReinputRequest {
            process_id,
            data: AgentRunShell(&launch.command).format_input(command, token, set_pager),
        }
    }

    pub(super) fn for_new_terminal(
        settings: &TerminalSettings,
        command: &str,
        token: Option<&str>,
    ) -> (String, Vec<u8>) {
        let shell = TerminalTheme::resolve_from(settings, &settings.default_theme).shell;
        let input = AgentRunShell(&shell).format_input(command, token, true);
        (shell, input)
    }

    pub(super) fn validate(&self) -> Result<(), String> {
        if vmux_path::Executable::find(self.0).is_some() {
            Ok(())
        } else {
            Err(format!(
                "terminal shell not found or not executable: {}",
                self.0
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
