use std::collections::HashMap;

use super::{
    AddRequest, CreateFolderRequest, PinRequest, PinUrlRequest, RemoveRequest, UnpinRequest,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde::Deserialize;
use vmux_api::PageIcon;
use vmux_api::protocol::{
    AgentBookmark, AgentBookmarkNode, AgentBookmarks, AgentPayload, AgentQueryResult, AgentRequest,
    ClientMessage,
};
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::{Collapsed, PageMetadata, ToolCallSet, Uuid};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{
    AddedTool, CommandCall, QueryCall, QueryMessage, ToolInputPlugin, ToolQueryPlugin,
};
use vmux_transport::ServiceRequest;

pub struct BookmarkToolPlugin;

impl Plugin for BookmarkToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            super::cli::BookmarkCliPlugin,
            ToolInputPlugin::<BookmarkListTool>::default(),
            ToolInputPlugin::<BookmarkAddTool>::default(),
            ToolInputPlugin::<BookmarkRemoveTool>::default(),
            ToolInputPlugin::<BookmarkUnpinTool>::default(),
            ToolInputPlugin::<BookmarkPinTool>::default(),
            ToolInputPlugin::<BookmarkFolderCreateTool>::default(),
            ToolQueryPlugin::<AgentBookmarkList>::default(),
        ))
        .add_systems(
            Update,
            (
                list,
                add.pipe(apply_commands),
                remove.pipe(apply_commands),
                pin.pipe(apply_commands),
                unpin.pipe(apply_commands),
                create_folder.pipe(apply_commands),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(PostUpdate, answer_queries);
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkListTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkAddTool {
    url: String,
    title: Option<String>,
    favicon_url: Option<String>,
    folder: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkRemoveTool {
    uuid: String,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkUnpinTool {
    uuid: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExistingPin {
    uuid: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PagePin {
    url: String,
    title: Option<String>,
    favicon_url: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(untagged)]
enum BookmarkPinTool {
    Existing(ExistingPin),
    Page(PagePin),
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct BookmarkFolderCreateTool {
    name: String,
    parent: Option<String>,
}

#[vmux_api::agent]
struct AgentBookmarkList;

fn list(mut commands: Commands, calls: Populated<Entity, AddedTool<BookmarkListTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(QueryCall(AgentRequest::try_from(AgentPayload(
                &AgentBookmarkList,
            ))));
    }
}

#[derive(Clone, Copy)]
struct BookmarkUrlPolicy(bool);

impl From<&str> for BookmarkUrlPolicy {
    fn from(url: &str) -> Self {
        let trimmed = url.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return Self(false);
        }
        let Some((scheme, _)) = trimmed.split_once("://") else {
            return Self(false);
        };
        Self(
            ["http", "https", "vmux", "file", "git"]
                .iter()
                .any(|allowed| scheme.eq_ignore_ascii_case(allowed)),
        )
    }
}

fn apply_commands(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(CommandCall(command));
    }
}

fn add(
    requests: Populated<(Entity, &BookmarkAddTool), AddedTool<BookmarkAddTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let url = args.url.trim();
        let command = if url.is_empty() {
            Err("bookmark_add.url is required".to_string())
        } else if !BookmarkUrlPolicy::from(url).0 {
            Err("bookmark_add.url scheme is not allowed".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AddRequest {
                metadata: PageMetadata {
                    url: url.to_string(),
                    title: args.title.clone().unwrap_or_default(),
                    icon: PageIcon::from(args.favicon_url.clone().unwrap_or_default()),
                    bg_color: None,
                },
                folder: args.folder.clone(),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn remove(
    requests: Populated<(Entity, &BookmarkRemoveTool), AddedTool<BookmarkRemoveTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.uuid.trim().is_empty() {
            Err("bookmark_remove.uuid is required".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&RemoveRequest {
                uuid: args.uuid.clone(),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn pin(
    requests: Populated<(Entity, &BookmarkPinTool), AddedTool<BookmarkPinTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = match args {
            BookmarkPinTool::Existing(args) => {
                if args.uuid.trim().is_empty() {
                    Err("bookmark_pin.uuid is required".to_string())
                } else {
                    AgentRequest::try_from(AgentPayload(&PinRequest {
                        uuid: args.uuid.clone(),
                    }))
                }
            }
            BookmarkPinTool::Page(args) => {
                let url = args.url.trim();
                if url.is_empty() {
                    Err("bookmark_pin.url is required".to_string())
                } else if !BookmarkUrlPolicy::from(url).0 {
                    Err("bookmark_pin.url scheme is not allowed".to_string())
                } else {
                    AgentRequest::try_from(AgentPayload(&PinUrlRequest {
                        metadata: PageMetadata {
                            url: url.to_string(),
                            title: args.title.clone().unwrap_or_default(),
                            icon: PageIcon::from(args.favicon_url.clone().unwrap_or_default()),
                            bg_color: None,
                        },
                    }))
                }
            }
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn unpin(
    requests: Populated<(Entity, &BookmarkUnpinTool), AddedTool<BookmarkUnpinTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.uuid.trim().is_empty() {
            Err("bookmark_unpin.uuid is required".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&UnpinRequest {
                uuid: args.uuid.clone(),
            }))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn create_folder(
    requests: Populated<(Entity, &BookmarkFolderCreateTool), AddedTool<BookmarkFolderCreateTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.name.trim().is_empty() {
            Err("bookmark_folder_create.name is required".to_string())
        } else {
            let parent = args
                .parent
                .as_deref()
                .map(str::trim)
                .filter(|parent| !parent.is_empty())
                .map(str::to_string);
            let request = CreateFolderRequest {
                name: args.name.clone(),
                parent,
            };
            AgentRequest::try_from(AgentPayload(&request))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

fn answer_queries(
    mut requests: PopulatedMessageReader<QueryMessage<AgentBookmarkList>>,
    pins: Query<(&Uuid, &PageMetadata, &BookmarkOrder), With<Pin>>,
    folders: Query<
        (
            Entity,
            &Uuid,
            &Name,
            Option<&Children>,
            Has<Collapsed>,
            &BookmarkOrder,
            Has<ChildOf>,
        ),
        With<Folder>,
    >,
    bookmarks: Query<(&Uuid, &PageMetadata, &BookmarkOrder, Has<ChildOf>), With<Bookmark>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let to_bm = |u: &Uuid, m: &PageMetadata| AgentBookmark {
        uuid: u.0.clone(),
        url: m.url.clone(),
        title: m.title.clone(),
        favicon_url: m.icon.as_ref().to_string(),
    };
    let mut pin_rows: Vec<_> = pins.iter().map(|(u, m, o)| (o.0, to_bm(u, m))).collect();
    pin_rows.sort_by_key(|(order, _)| *order);
    let pin_list = pin_rows.into_iter().map(|(_, b)| b).collect();

    let mut root_folder_entities = Vec::new();
    let mut stack = Vec::new();
    for (entity, _, _, _, _, _, has_parent) in &folders {
        if !has_parent {
            root_folder_entities.push(entity);
            stack.push((entity, false));
        }
    }
    let mut built: HashMap<Entity, (u32, AgentBookmarkNode)> = HashMap::new();
    while let Some((entity, visited)) = stack.pop() {
        let Ok((_, uuid, name, children, collapsed, order, _)) = folders.get(entity) else {
            continue;
        };
        if !visited {
            stack.push((entity, true));
            for child in children.into_iter().flatten().copied() {
                if folders.contains(child) {
                    stack.push((child, false));
                }
            }
            continue;
        }
        let mut child_rows = Vec::new();
        for child in children.into_iter().flatten().copied() {
            if let Ok((cu, m, co, _)) = bookmarks.get(child) {
                child_rows.push((
                    co.0,
                    AgentBookmarkNode::Entry {
                        bookmark: to_bm(cu, m),
                    },
                ));
            } else if let Some(subfolder) = built.remove(&child) {
                child_rows.push(subfolder);
            }
        }
        child_rows.sort_by_key(|(order, _)| *order);
        built.insert(
            entity,
            (
                order.0,
                AgentBookmarkNode::Folder {
                    uuid: uuid.0.clone(),
                    name: name.to_string(),
                    collapsed,
                    children: child_rows.into_iter().map(|(_, node)| node).collect(),
                },
            ),
        );
    }

    let mut root_rows: Vec<_> = root_folder_entities
        .into_iter()
        .filter_map(|entity| built.remove(&entity))
        .collect();
    for (u, m, o, has_parent) in &bookmarks {
        if !has_parent {
            root_rows.push((
                o.0,
                AgentBookmarkNode::Entry {
                    bookmark: to_bm(u, m),
                },
            ));
        }
    }
    root_rows.sort_by_key(|(order, _)| *order);
    let snapshot = AgentBookmarks {
        pins: pin_list,
        roots: root_rows.into_iter().map(|(_, node)| node).collect(),
    };
    for request in requests.read() {
        let result = serde_json::to_string(&snapshot).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((request.request_id, result)),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::AgentRequestId;

    #[test]
    fn bookmark_list_preserves_nested_subfolders_without_flattening() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            BookmarkToolPlugin,
        ));
        let root = app
            .world_mut()
            .spawn((
                Folder,
                Uuid("root-folder".into()),
                Name::new("Work"),
                BookmarkOrder(0),
            ))
            .id();
        let sub = app
            .world_mut()
            .spawn((
                Folder,
                Uuid("sub-folder".into()),
                Name::new("Docs"),
                BookmarkOrder(1),
                ChildOf(root),
            ))
            .id();
        app.world_mut().spawn((
            Bookmark,
            Uuid("bm-1".into()),
            PageMetadata {
                url: "https://example.com".into(),
                title: "Example".into(),
                icon: PageIcon::default(),
                bg_color: None,
            },
            BookmarkOrder(0),
            ChildOf(sub),
        ));
        let request_id = AgentRequestId([7; 16]);
        app.world_mut().write_message(QueryMessage {
            request_id,
            payload: AgentBookmarkList,
        });
        app.update();

        let mut reader = app.world_mut().resource_mut::<Messages<ServiceRequest>>();
        let response = reader
            .drain()
            .find_map(|ServiceRequest(msg)| match msg {
                ClientMessage::AgentQueryResult(res)
                    if res.request_id == request_id && !res.is_error =>
                {
                    Some(res.content)
                }
                _ => None,
            })
            .expect("bookmark list response");
        let parsed: AgentBookmarks = serde_json::from_str(&response).unwrap();
        assert_eq!(parsed.roots.len(), 1);
        match &parsed.roots[0] {
            AgentBookmarkNode::Folder { uuid, children, .. } => {
                assert_eq!(uuid, "root-folder");
                assert_eq!(children.len(), 1);
                match &children[0] {
                    AgentBookmarkNode::Folder { uuid, children, .. } => {
                        assert_eq!(uuid, "sub-folder");
                        assert_eq!(children.len(), 1);
                    }
                    _ => panic!("expected nested subfolder"),
                }
            }
            _ => panic!("expected root folder"),
        }
    }
}
