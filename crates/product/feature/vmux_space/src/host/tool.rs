use bevy_app::prelude::*;
#[cfg(test)]
use bevy_cef::prelude::HostWindow;
use bevy_ecs::prelude::*;
#[cfg(test)]
use bevy_window::Window;
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::protocol::{AgentQueryResult, AgentRequest, AgentSpace, ClientMessage};
use vmux_ecs::service::{ServiceMessageSet, ServiceRequest};
use vmux_ecs::{Active, Order, ProcessAnchor};
use vmux_feature::manifest::FeaturePlugin;
use vmux_layout::space::{Space, SpaceId};
use vmux_layout::window::{FocusedWindow, WindowHierarchy};
use vmux_tool::{
    AddedTool, CliRenderedOutput, CliToolCompleted, CliToolRequest, CliToolSet, CompletedCliTool,
    ToolCommand, ToolDispatchSet, ToolQuery, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet,
};

use super::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktreeOnBranch, AgentListSpaces,
    AgentPrepareWorktree, AgentSpaceCreate, AgentSpaceDelete, AgentSpaceRename,
};
pub struct SpaceToolPlugin;

impl Plugin for SpaceToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_systems(
                Update,
                (
                    list_spaces,
                    create,
                    rename,
                    delete,
                    select_project,
                    create_worktree,
                )
                    .in_set(ToolDispatchSet),
            )
            .add_systems(
                Update,
                answer_queries
                    .in_set(ToolQueryRouteSet)
                    .after(ServiceMessageSet),
            )
            .add_systems(Update, format_list.in_set(CliToolSet::Format));
    }
}

fn answer_queries(
    mut queries: MessageReader<ToolQueryRequest>,
    spaces: Query<(Entity, &SpaceId, &Name, Has<Active>, Option<&Order>), With<Space>>,
    profile: vmux_ecs::profile::CurrentProfile,
    focused_window: FocusedWindow,
    hierarchy: WindowHierarchy,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id != AgentListSpaces::ID {
            continue;
        }
        handled.write(ToolQueryHandled(request.request_id));
        if let Err(error) = serde_json::from_slice::<AgentListSpaces>(&request.query.body) {
            service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::text(request.request_id, Err(error.to_string())),
            )));
            continue;
        }
        let profile = profile.label().unwrap_or("Personal");
        let mut rows: Vec<(u32, AgentSpace)> = Vec::new();
        for (entity, id, name, is_active, order) in &spaces {
            let local = focused_window
                .entity()
                .is_some_and(|focused| hierarchy.get(entity) == Some(focused));
            let order = order.map(|order| order.0).unwrap_or(u32::MAX);
            if let Some((existing_order, row)) =
                rows.iter_mut().find(|(_, existing)| existing.id == id.0)
            {
                *existing_order = (*existing_order).min(order);
                if local {
                    row.is_active = is_active;
                }
                continue;
            }
            rows.push((
                order,
                AgentSpace {
                    id: id.0.clone(),
                    name: name.to_string(),
                    profile: profile.to_string(),
                    is_active: local && is_active,
                },
            ));
        }
        rows.sort_by_key(|(order, _)| *order);
        let rows = rows.into_iter().map(|(_, row)| row).collect::<Vec<_>>();
        let result = serde_json::to_string(&rows).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
        )));
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListSpacesTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateSpaceTool {
    name: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameSpaceTool {
    space_id: String,
    name: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteSpaceTool {
    space_id: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectProjectTool {
    path: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateWorktreeTool {
    branch: Option<String>,
    path: Option<String>,
    task: Option<String>,
    #[serde(default)]
    create: bool,
}

fn list_spaces(mut commands: Commands, calls: Query<Entity, AddedTool<ListSpacesTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(ToolQuery(AgentRequest::encode(&AgentListSpaces)));
    }
}

fn create(
    mut commands: Commands,
    requests: Query<(Entity, &CreateSpaceTool), AddedTool<CreateSpaceTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::encode(&AgentSpaceCreate {
                name: args.name.clone().filter(|name| !name.trim().is_empty()),
            })));
    }
}

fn rename(
    mut commands: Commands,
    requests: Query<(Entity, &RenameSpaceTool), AddedTool<RenameSpaceTool>>,
) {
    for (entity, args) in &requests {
        let command = if args.space_id.trim().is_empty() {
            Err("rename_space.space_id is empty".to_string())
        } else if args.name.trim().is_empty() {
            Err("rename_space.name is empty".to_string())
        } else {
            AgentRequest::encode(&AgentSpaceRename {
                space_id: args.space_id.clone(),
                name: args.name.clone(),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn delete(
    mut commands: Commands,
    requests: Query<(Entity, &DeleteSpaceTool), AddedTool<DeleteSpaceTool>>,
) {
    for (entity, args) in &requests {
        let space_id = &args.space_id;
        let command = if space_id.trim().is_empty() {
            Err("delete_space.space_id is empty".to_string())
        } else {
            AgentRequest::encode(&AgentSpaceDelete {
                space_id: space_id.clone(),
            })
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn select_project(
    mut commands: Commands,
    requests: Query<
        (Entity, &Name, Option<&ProcessAnchor>, &SelectProjectTool),
        Added<SelectProjectTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str()).and_then(|anchor| match args
            .path
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
        {
            Some(path) => AgentRequest::encode(&AgentChooseWorkspaceAtPath { anchor, path }),
            None => AgentRequest::encode(&AgentChooseWorkspace { anchor }),
        });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn create_worktree(
    mut commands: Commands,
    requests: Query<
        (Entity, &Name, Option<&ProcessAnchor>, &CreateWorktreeTool),
        Added<CreateWorktreeTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str()).and_then(|anchor| {
            let branch = args
                .branch
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string);
            let path = args
                .path
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .map(str::to_string);
            if let Some(branch) = branch {
                AgentRequest::encode(&AgentCreateWorktreeOnBranch {
                    anchor,
                    branch,
                    project: path,
                })
            } else {
                AgentRequest::encode(&AgentPrepareWorktree {
                    anchor,
                    path,
                    task: args
                        .task
                        .as_deref()
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_string),
                    create: args.create,
                })
            }
        });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn format_list(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if request.command != "agent.space.list"
            || request.json
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let rendered = match serde_json::from_str::<Vec<AgentSpace>>(&completed.text) {
            Ok(spaces) => spaces
                .iter()
                .map(|space| {
                    let marker = if space.is_active { "*" } else { " " };
                    format!("{marker} {}\t{}\t({})", space.id, space.name, space.profile)
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(_) => completed.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_spaces_are_global_but_active_state_is_window_local() {
        let mut app = App::new();
        app.add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_systems(Update, answer_queries);
        let first_window = app.world_mut().spawn(Window::default()).id();
        let second_window = app.world_mut().spawn((Window::default(), Active)).id();
        let first_root = app.world_mut().spawn(HostWindow(first_window)).id();
        let second_root = app.world_mut().spawn(HostWindow(second_window)).id();
        app.world_mut().spawn((
            Space,
            SpaceId("shared".to_string()),
            Name::new("shared"),
            Active,
            ChildOf(first_root),
        ));
        app.world_mut().spawn((
            Space,
            SpaceId("shared".to_string()),
            Name::new("shared"),
            ChildOf(second_root),
        ));
        app.world_mut().spawn((
            Space,
            SpaceId("local".to_string()),
            Name::new("local"),
            Active,
            ChildOf(second_root),
        ));
        let request_id = vmux_api::protocol::AgentRequestId([1; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id,
            query: AgentRequest::encode(&AgentListSpaces).unwrap(),
        });

        app.update();

        let requests = app.world().resource::<Messages<ServiceRequest>>();
        let mut cursor = requests.get_cursor();
        let response = cursor.read(requests).next().expect("space response");
        let ClientMessage::AgentQueryResult(result) = &response.0 else {
            panic!("expected spaces result");
        };
        let rows = serde_json::from_str::<Vec<AgentSpace>>(&result.content).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            !rows
                .iter()
                .find(|row| row.id == "shared")
                .unwrap()
                .is_active
        );
        assert!(rows.iter().find(|row| row.id == "local").unwrap().is_active);
    }

    #[test]
    fn space_list_formatting_produces_concise_default_and_skips_json() {
        let mut app = App::new();
        app.add_systems(Update, format_list);
        let payload = r#"[{"id":"s1","name":"Work","profile":"personal","is_active":true}]"#;
        let plain = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.space.list".into(),
                    json: false,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        let json = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.space.list".into(),
                    json: true,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload.into(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        app.update();

        assert_eq!(
            app.world().get::<CliRenderedOutput>(plain).unwrap().0,
            Ok("* s1\tWork\t(personal)".into())
        );
        assert!(app.world().get::<CliRenderedOutput>(json).is_none());
    }
}
