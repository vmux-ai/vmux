#[vmux_feature::command::command("terminal_close")]
#[derive(bevy::prelude::Message)]
pub(super) struct TerminalCloseRequest;

#[vmux_feature::command::command("terminal_next")]
#[derive(bevy::prelude::Message)]
pub(super) struct TerminalNextRequest;

#[vmux_feature::command::command("terminal_prev")]
#[derive(bevy::prelude::Message)]
pub(super) struct TerminalPrevRequest;

#[vmux_feature::command::command("terminal_clear")]
#[derive(bevy::prelude::Message)]
pub(super) struct TerminalClearRequest;

#[vmux_feature::command::command("terminal_copy_mode")]
#[derive(bevy::prelude::Message)]
pub(super) struct CopyModeRequest;

#[vmux_feature::command::command("send_prefix")]
#[derive(bevy::prelude::Message)]
pub(super) struct SendPrefixRequest;

#[vmux_feature::command::command("respawn_pane")]
#[derive(bevy::prelude::Message)]
pub(super) struct RespawnPaneRequest;

#[vmux_feature::command::command("pipe_pane")]
#[derive(bevy::prelude::Message, Clone, Debug, PartialEq, Eq)]
pub struct PipePaneRequest {
    pub path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_mcp_definitions_are_the_dispatchable_command_set() {
        let definitions = (crate::Feature::MANIFEST.manifest())
            .commands
            .iter()
            .cloned()
            .map(vmux_feature::command::CommandDefinition::from)
            .collect::<Vec<_>>();
        let tools = definitions
            .iter()
            .filter_map(|definition| {
                vmux_api::protocol::AgentCommandTool::try_from(definition).ok()
            })
            .filter(|tool| {
                let invocation = vmux_feature::command::CommandInvocation::new(
                    bevy::prelude::Entity::PLACEHOLDER,
                    &tool.name,
                );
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
            let invocation = vmux_feature::command::CommandInvocation::new(
                bevy::prelude::Entity::PLACEHOLDER,
                tool.name,
            );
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
