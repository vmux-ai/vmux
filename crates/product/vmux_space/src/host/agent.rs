use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ProcessId};
use vmux_api::target::TargetSpec;
use vmux_contract::agent::{
    AgentCommandResponse, AgentRequestMessage, AgentRequestRoutePlugin, AgentRequestRouteSet,
};
use vmux_contract::layout::space::{Space, SpaceId};

#[vmux_api::agent]
pub struct AgentSpaceCreate {
    pub name: Option<String>,
}

#[vmux_api::agent]
pub struct AgentSpaceRename {
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    pub name: String,
}

#[vmux_api::agent]
pub struct AgentSpaceDelete {
    #[serde(default)]
    pub space_id: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
}

#[vmux_api::agent(Copy, Eq)]
pub struct AgentCreateWorktree {
    pub anchor: ProcessId,
}

#[vmux_api::agent(Copy, Eq)]
pub struct AgentChooseWorkspace {
    pub anchor: ProcessId,
}

#[vmux_api::agent]
pub struct AgentCreateWorktreeOnBranch {
    pub anchor: ProcessId,
    pub branch: String,
    pub project: Option<String>,
}

#[vmux_api::agent]
pub struct AgentChooseWorkspaceAtPath {
    pub anchor: ProcessId,
    pub path: String,
}

#[vmux_api::agent]
pub struct AgentPrepareWorktree {
    pub anchor: ProcessId,
    pub path: Option<String>,
    pub task: Option<String>,
    pub create: bool,
}

#[vmux_api::agent(Default, Eq)]
pub struct AgentListSpaces {
    #[serde(default)]
    pub target: Option<String>,
}

pub(super) struct SpaceAgentPlugin;

impl Plugin for SpaceAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            super::agent_workspace::AgentWorkspaceRequestPlugin,
            super::workspace::WorkspaceAgentPlugin,
            AgentRequestRoutePlugin::<AgentSpaceCreate>::default(),
            AgentRequestRoutePlugin::<AgentSpaceRename>::default(),
            AgentRequestRoutePlugin::<AgentSpaceDelete>::default(),
        ))
        .add_systems(Update, (create, rename, delete).after(AgentRequestRouteSet));
    }
}

fn create(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSpaceCreate>>,
    mut create: MessageWriter<crate::SpaceCreateRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    for request in requests.read() {
        create.write(crate::SpaceCreateRequest {
            name: request.payload.name.clone().unwrap_or_default(),
        });
        responses.write(AgentCommandResponse::from(request.reply));
    }
}

fn rename(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSpaceRename>>,
    spaces: Query<(&SpaceId, Option<&Name>), With<Space>>,
    mut rename: MessageWriter<crate::SpaceRenameRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let all: Vec<(&str, Option<&str>)> = spaces
        .iter()
        .map(|(id, name)| (id.0.as_str(), name.map(Name::as_str)))
        .collect();
    for request in requests.read() {
        let target = request
            .payload
            .target
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let space_id = request
            .payload
            .space_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let resolved = if let Some(raw) = target {
            TargetSpec::try_from(raw)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    let key = spec
                        .session
                        .as_deref()
                        .ok_or_else(|| "target must specify a space name or ID".to_string())?;
                    all.iter()
                        .find(|(id, _)| *id == key)
                        .or_else(|| all.iter().find(|(id, _)| id.eq_ignore_ascii_case(key)))
                        .or_else(|| all.iter().find(|(_, name)| *name == Some(key)))
                        .or_else(|| {
                            all.iter()
                                .find(|(_, name)| name.is_some_and(|n| n.eq_ignore_ascii_case(key)))
                        })
                        .map(|(id, _)| (*id).to_string())
                        .ok_or_else(|| format!("target space not found: {key}"))
                })
        } else if let Some(id) = space_id {
            if all.is_empty() {
                Ok(id.to_string())
            } else {
                all.iter()
                    .find(|(sid, _)| *sid == id)
                    .or_else(|| all.iter().find(|(sid, _)| sid.eq_ignore_ascii_case(id)))
                    .or_else(|| all.iter().find(|(_, name)| *name == Some(id)))
                    .or_else(|| {
                        all.iter()
                            .find(|(_, name)| name.is_some_and(|n| n.eq_ignore_ascii_case(id)))
                    })
                    .map(|(sid, _)| (*sid).to_string())
                    .ok_or_else(|| format!("target space not found: {id}"))
            }
        } else {
            Err("space_id or target is required".to_string())
        };
        let result = match resolved {
            Ok(space_id) => {
                rename.write(crate::SpaceRenameRequest {
                    space_id,
                    name: request.payload.name.clone(),
                });
                AgentCommandResult::Ok
            }
            Err(error) => AgentCommandResult::Error(error),
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

fn delete(
    mut requests: PopulatedMessageReader<AgentRequestMessage<AgentSpaceDelete>>,
    spaces: Query<(&SpaceId, Option<&Name>), With<Space>>,
    mut delete: MessageWriter<crate::SpaceDeleteRequest>,
    mut responses: MessageWriter<AgentCommandResponse>,
) {
    let all: Vec<(&str, Option<&str>)> = spaces
        .iter()
        .map(|(id, name)| (id.0.as_str(), name.map(Name::as_str)))
        .collect();
    for request in requests.read() {
        let target = request
            .payload
            .target
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let space_id = request
            .payload
            .space_id
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty());
        let resolved = if let Some(raw) = target {
            TargetSpec::try_from(raw)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    let key = spec
                        .session
                        .as_deref()
                        .ok_or_else(|| "target must specify a space name or ID".to_string())?;
                    all.iter()
                        .find(|(id, _)| *id == key)
                        .or_else(|| all.iter().find(|(id, _)| id.eq_ignore_ascii_case(key)))
                        .or_else(|| all.iter().find(|(_, name)| *name == Some(key)))
                        .or_else(|| {
                            all.iter()
                                .find(|(_, name)| name.is_some_and(|n| n.eq_ignore_ascii_case(key)))
                        })
                        .map(|(id, _)| (*id).to_string())
                        .ok_or_else(|| format!("target space not found: {key}"))
                })
        } else if let Some(id) = space_id {
            if all.is_empty() {
                Ok(id.to_string())
            } else {
                all.iter()
                    .find(|(sid, _)| *sid == id)
                    .or_else(|| all.iter().find(|(sid, _)| sid.eq_ignore_ascii_case(id)))
                    .or_else(|| all.iter().find(|(_, name)| *name == Some(id)))
                    .or_else(|| {
                        all.iter()
                            .find(|(_, name)| name.is_some_and(|n| n.eq_ignore_ascii_case(id)))
                    })
                    .map(|(sid, _)| (*sid).to_string())
                    .ok_or_else(|| format!("target space not found: {id}"))
            }
        } else {
            Err("space_id or target is required".to_string())
        };
        let result = match resolved {
            Ok(space_id) => {
                delete.write(crate::SpaceDeleteRequest { space_id });
                AgentCommandResult::Ok
            }
            Err(error) => AgentCommandResult::Error(error),
        };
        responses.write(AgentCommandResponse::from((request.reply, result)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::AgentRequestId;
    use vmux_contract::agent::{AgentReply, CommandOrigin};

    #[test]
    fn rename_and_delete_resolve_space_target_and_reject_missing() {
        let mut app = App::new();
        app.add_message::<AgentRequestMessage<AgentSpaceRename>>()
            .add_message::<AgentRequestMessage<AgentSpaceDelete>>()
            .add_message::<crate::SpaceRenameRequest>()
            .add_message::<crate::SpaceDeleteRequest>()
            .add_message::<AgentCommandResponse>()
            .add_systems(Update, (rename, delete));
        app.world_mut()
            .spawn((Space, SpaceId("work".into()), Name::new("Work")));

        let rename_id = AgentRequestId::default();
        let delete_id = AgentRequestId::default();

        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply {
                request_id: rename_id,
            },
            origin: CommandOrigin::User,
            payload: AgentSpaceRename {
                space_id: None,
                target: Some("Work".into()),
                name: "Office".into(),
            },
        });
        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply {
                request_id: delete_id,
            },
            origin: CommandOrigin::User,
            payload: AgentSpaceDelete {
                space_id: None,
                target: Some("missing".into()),
            },
        });
        app.update();

        let renames: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<crate::SpaceRenameRequest>>()
            .drain()
            .collect();
        assert_eq!(renames.len(), 1);
        assert_eq!(renames[0].space_id, "work");
        assert_eq!(renames[0].name, "Office");

        let responses: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<AgentCommandResponse>>()
            .drain()
            .collect();
        assert_eq!(responses.len(), 2);
        let rename_response = responses
            .iter()
            .find(|response| response.request_id == rename_id)
            .expect("rename response");
        let delete_response = responses
            .iter()
            .find(|response| response.request_id == delete_id)
            .expect("delete response");
        assert_eq!(rename_response.result, AgentCommandResult::Ok);
        assert!(matches!(
            &delete_response.result,
            AgentCommandResult::Error(msg) if msg.contains("target space not found")
        ));
    }
}
