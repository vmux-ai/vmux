use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::protocol::layout::{Focus, LayoutSnapshot};
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_contract::AgentOpenBeside;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestApplySet, AgentRequestBlocked, AgentRequestMessage,
    AgentRequestRoutePlugin, AgentRequestRouteSet, CommandOrigin,
};

use crate::stack::FocusedStack;
use crate::target::LayoutTargets;

#[vmux_api::agent]
pub(super) struct AgentFocusPane {
    pub pane: String,
}

#[vmux_api::agent]
pub(super) struct AgentUpdateLayout {
    pub layout: LayoutSnapshot,
}

#[vmux_api::agent(Eq)]
pub(super) struct AgentReadLayout {
    pub anchor: Option<ProcessId>,
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

#[vmux_api::agent(Eq)]
pub(super) struct AgentSelectTab {
    #[serde(default)]
    pub index: Option<u8>,
    #[serde(default)]
    pub target: Option<String>,
}

pub(super) struct LayoutAgentPlugin;

impl Plugin for LayoutAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AgentRequestRoutePlugin::<AgentFocusPane>::default(),
            AgentRequestRoutePlugin::<AgentUpdateLayout>::default(),
            AgentRequestRoutePlugin::<AgentOpenBeside>::default(),
            AgentRequestRoutePlugin::<AgentSelectTab>::default(),
        ))
        .add_message::<FocusPaneRequest>()
        .add_systems(
            Update,
            (
                request_focus,
                focus_pane,
                select_tab,
                update.before(crate::apply::Accept),
            )
                .chain()
                .after(AgentRequestRouteSet),
        )
        .add_systems(Update, open_beside.in_set(AgentRequestApplySet));
    }
}

fn open_beside(
    mut requests: MessageReader<AgentRequestMessage<AgentOpenBeside>>,
    mut blocked: MessageReader<AgentRequestBlocked>,
    anchors: Query<(&ProcessId, &ChildOf)>,
    child_of: Query<&ChildOf>,
    targets: LayoutTargets,
    mut open: MessageWriter<crate::OpenBesideRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let blocked = blocked
        .read()
        .map(|blocked| (blocked.anchor, blocked.reason.clone()))
        .collect::<HashMap<_, _>>();
    for request in requests.read() {
        let result = if let Some(reason) = request
            .payload
            .anchor
            .and_then(|anchor| blocked.get(&anchor))
        {
            AgentCommandResult::Error(reason.clone())
        } else {
            let pane = if let Some(raw_target) = request
                .payload
                .target
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                TargetSpec::try_from(raw_target)
                    .map_err(|error| error.to_string())
                    .and_then(|spec| {
                        targets
                            .resolve(&spec, request.payload.anchor)
                            .map_err(String::from)
                    })
                    .and_then(|resolved| {
                        resolved
                            .pane
                            .ok_or_else(|| format!("target '{raw_target}' has no pane"))
                    })
            } else if let Some(anchor) = request.payload.anchor {
                anchors
                    .iter()
                    .find_map(|(process_id, child_of)| {
                        (*process_id == anchor).then_some(child_of.parent())
                    })
                    .and_then(|stack| child_of.get(stack).ok())
                    .map(ChildOf::parent)
                    .ok_or_else(|| "self process not found".to_string())
            } else {
                Err("open_page requires an anchor or target".to_string())
            };
            match pane {
                Err(error) => AgentCommandResult::Error(error),
                Ok(pane) => {
                    open.write(crate::OpenBesideRequest {
                        pane,
                        direction: request.payload.direction.map(Into::into),
                        url: request.payload.url.clone(),
                        request_id: None,
                        focus: request.payload.focus
                            && matches!(request.origin, CommandOrigin::User),
                    });
                    AgentCommandResult::Ok
                }
            }
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

#[derive(Message, Clone)]
struct FocusPaneRequest {
    pane: String,
}

fn request_focus(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentFocusPane>>,
    mut focus: MessageWriter<FocusPaneRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let result = if matches!(request.origin, CommandOrigin::User) {
            focus.write(FocusPaneRequest {
                pane: request.payload.pane.clone(),
            });
            AgentCommandResult::Ok
        } else {
            AgentCommandResult::Error("focus_pane is disabled for agents".to_string())
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn focus_pane(
    mut requests: PopulatedMessageReader<FocusPaneRequest>,
    panes: Query<(), With<crate::pane::Pane>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(crate::protocol::NodeId(kind, bits)) =
            crate::protocol::NodeId::try_from(request.pane.as_str())
        else {
            continue;
        };
        if kind != crate::protocol::NodeKind::Pane {
            continue;
        }
        let Some(entity) = Entity::try_from_bits(bits) else {
            continue;
        };
        if !panes.contains(entity) {
            continue;
        }
        commands.trigger(vmux_ecs::ActivateRequest { entity });
    }
}

fn select_tab(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSelectTab>>,
    targets: LayoutTargets,
    mut focus: MessageWriter<crate::tab::FocusRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        let resolved_index = if let Some(raw_target) = request
            .payload
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            TargetSpec::try_from(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    targets
                        .resolve_in_active_space(&spec, None)
                        .map_err(String::from)
                })
                .and_then(|resolved| {
                    resolved
                        .tab_index
                        .ok_or_else(|| "target did not resolve to a tab".to_string())
                })
        } else if let Some(index) = request.payload.index {
            if (1..=8).contains(&index) {
                Ok(index)
            } else {
                Err(format!(
                    "select_tab.index must be between 1 and 8, got {index}"
                ))
            }
        } else {
            Err("select_tab requires index or target".to_string())
        };
        let result = match resolved_index {
            Ok(index) => {
                focus.write(crate::tab::FocusRequest {
                    kind: crate::tab::TabFocus::Index,
                    index: Some(usize::from(index - 1)),
                });
                AgentCommandResult::Ok
            }
            Err(error) => AgentCommandResult::Error(error),
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn update(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentUpdateLayout>>,
    focus: FocusedStack,
    mut apply: MessageWriter<crate::apply::LayoutApplyRequest>,
) {
    for request in requests.read() {
        let mut snapshot = request.payload.layout.clone();
        if matches!(request.origin, CommandOrigin::Agent { .. }) {
            snapshot.focused = Focus {
                tab: focus.tab.map(|entity| {
                    crate::protocol::NodeId(crate::protocol::NodeKind::Tab, entity.to_bits())
                        .to_string()
                }),
                pane: focus.pane.map(|entity| {
                    crate::protocol::NodeId(crate::protocol::NodeKind::Pane, entity.to_bits())
                        .to_string()
                }),
                stack: focus.stack.map(|entity| {
                    crate::protocol::NodeId(crate::protocol::NodeKind::Stack, entity.to_bits())
                        .to_string()
                }),
            };
            if let Some(tab) = snapshot.focused.tab.as_deref() {
                for item in &mut snapshot.tabs {
                    item.is_active = item.id.as_deref() == Some(tab);
                }
            }
        }
        apply.write(crate::apply::LayoutApplyRequest {
            request_id: request.reply.request_id.0,
            snapshot,
        });
    }
}

#[cfg(test)]
mod tests;
