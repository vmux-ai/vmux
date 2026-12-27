use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use bevy_window::Window;
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::protocol::{AgentPayload, AgentQueryResult, AgentRequest, AgentSpace, ClientMessage};
use vmux_api::target::TargetSpec;
use vmux_contract::layout::space::{Space, SpaceId};
#[cfg(test)]
use vmux_contract::layout::window::WindowHost;
use vmux_contract::layout::window::{FocusedWindow, WindowHierarchy};
use vmux_ecs::{Active, Order, ProcessAnchor, ToolCallSet, ToolQuerySet};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, ToolCommand, ToolInputPlugin, ToolQuery, ToolQueryHandled, ToolQueryRequest,
};
use vmux_transport::{ServiceMessageSet, ServiceRequest};

use super::cli::SpaceCliPlugin;
use super::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktreeOnBranch, AgentListSpaces,
    AgentPrepareWorktree, AgentSpaceCreate, AgentSpaceDelete, AgentSpaceRename,
};
pub struct SpaceToolPlugin;

impl Plugin for SpaceToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            SpaceCliPlugin,
            ToolInputPlugin::<ListSpacesTool>::default(),
            ToolInputPlugin::<CreateSpaceTool>::default(),
            ToolInputPlugin::<RenameSpaceTool>::default(),
            ToolInputPlugin::<DeleteSpaceTool>::default(),
            ToolInputPlugin::<SelectProjectTool>::default(),
            ToolInputPlugin::<CreateWorktreeTool>::default(),
        ))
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
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            Update,
            answer_queries
                .in_set(ToolQuerySet::Route)
                .after(ServiceMessageSet),
        );
    }
}

fn answer_queries(
    mut queries: PopulatedMessageReader<ToolQueryRequest>,
    spaces: Query<(Entity, &SpaceId, &Name, Has<Active>, Option<&Order>), With<Space>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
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
        let query = match serde_json::from_slice::<Option<AgentListSpaces>>(&request.query.body) {
            Ok(query) => query.unwrap_or_default(),
            Err(error) => {
                service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                    AgentQueryResult::text(request.request_id, Err(error.to_string())),
                )));
                continue;
            }
        };
        let profile = profiles
            .single()
            .ok()
            .map_or("Personal", |current| current.name.as_str());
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
        let result = if let Some(raw_target) = query
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            TargetSpec::parse(raw_target)
                .map_err(|error| error.to_string())
                .and_then(|spec| {
                    let key = spec
                        .session
                        .as_deref()
                        .ok_or_else(|| "target must specify a space name or ID".to_string())?;
                    rows.iter()
                        .find(|space| space.id == key)
                        .or_else(|| rows.iter().find(|space| space.id.eq_ignore_ascii_case(key)))
                        .or_else(|| rows.iter().find(|space| space.name == key))
                        .or_else(|| {
                            rows.iter()
                                .find(|space| space.name.eq_ignore_ascii_case(key))
                        })
                        .cloned()
                        .ok_or_else(|| format!("target space not found: {key}"))
                })
                .and_then(|matched| {
                    serde_json::to_string(&vec![matched]).map_err(|error| error.to_string())
                })
        } else {
            serde_json::to_string(&rows).map_err(|error| error.to_string())
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
        )));
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListSpacesTool {
    #[serde(default)]
    target: Option<String>,
}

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
    #[serde(default)]
    space_id: Option<String>,
    #[serde(default)]
    target: Option<String>,
    name: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeleteSpaceTool {
    #[serde(default)]
    space_id: Option<String>,
    #[serde(default)]
    target: Option<String>,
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

fn list_spaces(
    mut commands: Commands,
    calls: Populated<(Entity, &ListSpacesTool), AddedTool<ListSpacesTool>>,
) {
    for (request, args) in &calls {
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let query = match target.as_deref().map(TargetSpec::parse) {
            Some(Err(error)) => Err(error.to_string()),
            _ => AgentRequest::try_from(AgentPayload(&AgentListSpaces { target })),
        };
        commands.entity(request).insert(ToolQuery(query));
    }
}

fn create(
    mut commands: Commands,
    requests: Populated<(Entity, &CreateSpaceTool), AddedTool<CreateSpaceTool>>,
) {
    for (entity, args) in &requests {
        commands
            .entity(entity)
            .insert(ToolCommand(AgentRequest::try_from(AgentPayload(
                &AgentSpaceCreate {
                    name: args.name.clone().filter(|name| !name.trim().is_empty()),
                },
            ))));
    }
}

fn rename(
    mut commands: Commands,
    requests: Populated<(Entity, &RenameSpaceTool), AddedTool<RenameSpaceTool>>,
) {
    for (entity, args) in &requests {
        let space_id = args
            .space_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let command = if args.name.trim().is_empty() {
            Err("rename_space.name is empty".to_string())
        } else if space_id.is_none() && target.is_none() {
            Err("rename_space requires space_id or target".to_string())
        } else if let Some(Err(error)) = target.as_deref().map(TargetSpec::parse) {
            Err(error.to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSpaceRename {
                space_id,
                target,
                name: args.name.clone(),
            }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn delete(
    mut commands: Commands,
    requests: Populated<(Entity, &DeleteSpaceTool), AddedTool<DeleteSpaceTool>>,
) {
    for (entity, args) in &requests {
        let space_id = args
            .space_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let target = args
            .target
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let command = if space_id.is_none() && target.is_none() {
            Err("delete_space requires space_id or target".to_string())
        } else if let Some(Err(error)) = target.as_deref().map(TargetSpec::parse) {
            Err(error.to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AgentSpaceDelete { space_id, target }))
        };
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn select_project(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &SelectProjectTool),
        Added<SelectProjectTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str())
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
                match args
                    .path
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_string)
                {
                    Some(path) => {
                        AgentRequest::try_from(AgentPayload(&AgentChooseWorkspaceAtPath {
                            anchor,
                            path,
                        }))
                    }
                    None => AgentRequest::try_from(AgentPayload(&AgentChooseWorkspace { anchor })),
                }
            });
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn create_worktree(
    mut commands: Commands,
    requests: Populated<
        (Entity, &Name, Option<&ProcessAnchor>, &CreateWorktreeTool),
        Added<CreateWorktreeTool>,
    >,
) {
    for (entity, name, anchor, args) in &requests {
        let command = ProcessAnchor::required(anchor, name.as_str())
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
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
                    AgentRequest::try_from(AgentPayload(&AgentCreateWorktreeOnBranch {
                        anchor,
                        branch,
                        project: path,
                    }))
                } else {
                    AgentRequest::try_from(AgentPayload(&AgentPrepareWorktree {
                        anchor,
                        path,
                        task: args
                            .task
                            .as_deref()
                            .map(str::trim)
                            .filter(|v| !v.is_empty())
                            .map(str::to_string),
                        create: args.create,
                    }))
                }
            });
        commands.entity(entity).insert(ToolCommand(command));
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
        let first_root = app.world_mut().spawn(WindowHost(first_window)).id();
        let second_root = app.world_mut().spawn(WindowHost(second_window)).id();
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
            query: AgentRequest::try_from(AgentPayload(&AgentListSpaces::default())).unwrap(),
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
    fn list_spaces_filters_by_target_and_rejects_missing_target() {
        let mut app = App::new();
        app.add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_systems(Update, answer_queries);
        app.world_mut()
            .spawn((Space, SpaceId("work".into()), Name::new("Work"), Active));
        let ok_id = vmux_api::protocol::AgentRequestId([2; 16]);
        let bad_id = vmux_api::protocol::AgentRequestId([3; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id: ok_id,
            query: AgentRequest::try_from(AgentPayload(&AgentListSpaces {
                target: Some("Work".into()),
            }))
            .unwrap(),
        });
        app.world_mut().write_message(ToolQueryRequest {
            request_id: bad_id,
            query: AgentRequest::try_from(AgentPayload(&AgentListSpaces {
                target: Some("missing".into()),
            }))
            .unwrap(),
        });
        app.update();

        let results: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(results.len(), 2);
        let ClientMessage::AgentQueryResult(ok) = &results[0].0 else {
            panic!("expected ok result");
        };
        assert!(!ok.is_error);
        let rows: Vec<AgentSpace> = serde_json::from_str(&ok.content).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "work");

        let ClientMessage::AgentQueryResult(err) = &results[1].0 else {
            panic!("expected err result");
        };
        assert!(err.is_error);
        assert!(err.content.contains("target space not found"));
    }
}
