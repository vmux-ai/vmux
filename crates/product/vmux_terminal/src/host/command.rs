#[vmux_manifest::command::command("terminal_close")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct TerminalCloseRequest;

#[vmux_manifest::command::command("terminal_next")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct TerminalNextRequest;

#[vmux_manifest::command::command("terminal_prev")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct TerminalPrevRequest;

#[vmux_manifest::command::command("terminal_clear")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct TerminalClearRequest;

#[vmux_manifest::command::command("terminal_copy_mode")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct CopyModeRequest;

#[vmux_manifest::command::command("send_prefix")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct SendPrefixRequest;

#[vmux_manifest::command::command("respawn_pane")]
#[derive(bevy_ecs::prelude::Message)]
pub(super) struct RespawnPaneRequest;

#[vmux_manifest::command::command("pipe_pane")]
#[derive(bevy_ecs::prelude::Message, Clone, Debug, PartialEq, Eq)]
pub struct PipePaneRequest {
    pub path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::Entity;
    use vmux_api::protocol::AgentCommandTool;
    use vmux_manifest::command::{CommandDefinition, CommandInvocation};
    use vmux_manifest::manifest::FeatureManifest;

    #[test]
    fn terminal_mcp_definitions_are_the_dispatchable_command_set() {
        let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
        let definitions = manifest
            .commands
            .iter()
            .cloned()
            .map(CommandDefinition::from)
            .collect::<Vec<_>>();
        let tools = definitions
            .iter()
            .filter_map(|definition| AgentCommandTool::try_from(definition).ok())
            .filter(|tool| {
                let invocation = CommandInvocation::from((Entity::PLACEHOLDER, &tool.name));
                TerminalCloseRequest::try_from(&invocation).is_ok()
                    || TerminalNextRequest::try_from(&invocation).is_ok()
                    || TerminalPrevRequest::try_from(&invocation).is_ok()
                    || TerminalClearRequest::try_from(&invocation).is_ok()
                    || CopyModeRequest::try_from(&invocation).is_ok()
                    || RespawnPaneRequest::try_from(&invocation).is_ok()
            })
            .collect::<Vec<_>>();

        assert_eq!(
            tools
                .iter()
                .map(|tool| tool.name.as_str())
                .collect::<Vec<_>>(),
            [
                "terminal_close",
                "terminal_next",
                "terminal_prev",
                "terminal_clear",
                "terminal_copy_mode",
                "respawn_pane",
            ],
        );
        for tool in tools {
            let invocation = CommandInvocation::from((Entity::PLACEHOLDER, tool.name));
            let dispatches = TerminalCloseRequest::try_from(&invocation).is_ok()
                || TerminalNextRequest::try_from(&invocation).is_ok()
                || TerminalPrevRequest::try_from(&invocation).is_ok()
                || TerminalClearRequest::try_from(&invocation).is_ok()
                || CopyModeRequest::try_from(&invocation).is_ok()
                || RespawnPaneRequest::try_from(&invocation).is_ok();
            assert!(dispatches);
        }
    }
}
