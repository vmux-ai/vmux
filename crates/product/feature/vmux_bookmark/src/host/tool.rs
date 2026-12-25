use super::{
    AddRequest, CreateFolderRequest, PinRequest, PinUrlRequest, RemoveRequest, UnpinRequest,
};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use serde::Deserialize;
use vmux_api::PageIcon;
use vmux_api::protocol::{
    AgentBookmark, AgentBookmarkNode, AgentBookmarks, AgentPayload, AgentQueryResult, AgentRequest,
    ClientMessage,
};
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{Bookmark, BookmarkOrder, Collapsed, Folder, PageMetadata, Pin, ToolCallSet, Uuid};
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, ToolCommand, ToolInputPlugin, ToolQuery, ToolQueryMessage, ToolQueryPlugin,
};

pub struct BookmarkToolPlugin;

impl Plugin for BookmarkToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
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
                list.run_if(any_with_component::<BookmarkListTool>),
                add.pipe(apply_commands)
                    .run_if(any_with_component::<BookmarkAddTool>),
                remove
                    .pipe(apply_commands)
                    .run_if(any_with_component::<BookmarkRemoveTool>),
                pin.pipe(apply_commands)
                    .run_if(any_with_component::<BookmarkPinTool>),
                unpin
                    .pipe(apply_commands)
                    .run_if(any_with_component::<BookmarkUnpinTool>),
                create_folder
                    .pipe(apply_commands)
                    .run_if(any_with_component::<BookmarkFolderCreateTool>),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            PostUpdate,
            answer_queries.run_if(on_message::<ToolQueryMessage<AgentBookmarkList>>),
        );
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

fn list(mut commands: Commands, calls: Query<Entity, AddedTool<BookmarkListTool>>) {
    for request in &calls {
        commands
            .entity(request)
            .insert(ToolQuery(AgentRequest::try_from(AgentPayload(
                &AgentBookmarkList,
            ))));
    }
}

struct BookmarkUrlPolicy<'a>(&'a str);

impl BookmarkUrlPolicy<'_> {
    fn is_allowed(&self) -> bool {
        let trimmed = self.0.trim();
        if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
            return false;
        }
        let Some((scheme, _)) = trimmed.split_once("://") else {
            return false;
        };
        ["http", "https", "vmux", "file", "git"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    }
}

fn apply_commands(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, command) in outcomes {
        commands.entity(entity).insert(ToolCommand(command));
    }
}

fn add(
    requests: Query<(Entity, &BookmarkAddTool), AddedTool<BookmarkAddTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let url = args.url.trim();
        let command = if url.is_empty() {
            Err("bookmark_add.url is required".to_string())
        } else if !BookmarkUrlPolicy(url).is_allowed() {
            Err("bookmark_add.url scheme is not allowed".to_string())
        } else {
            AgentRequest::try_from(AgentPayload(&AddRequest {
                metadata: PageMetadata {
                    url: url.to_string(),
                    title: args.title.clone().unwrap_or_default(),
                    icon: PageIcon::favicon(args.favicon_url.clone().unwrap_or_default()),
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
    requests: Query<(Entity, &BookmarkRemoveTool), AddedTool<BookmarkRemoveTool>>,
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
    requests: Query<(Entity, &BookmarkPinTool), AddedTool<BookmarkPinTool>>,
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
                } else if !BookmarkUrlPolicy(url).is_allowed() {
                    Err("bookmark_pin.url scheme is not allowed".to_string())
                } else {
                    AgentRequest::try_from(AgentPayload(&PinUrlRequest {
                        metadata: PageMetadata {
                            url: url.to_string(),
                            title: args.title.clone().unwrap_or_default(),
                            icon: PageIcon::favicon(args.favicon_url.clone().unwrap_or_default()),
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
    requests: Query<(Entity, &BookmarkUnpinTool), AddedTool<BookmarkUnpinTool>>,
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
    requests: Query<(Entity, &BookmarkFolderCreateTool), AddedTool<BookmarkFolderCreateTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &requests {
        let command = if args.name.trim().is_empty() {
            Err("bookmark_folder_create.name is required".to_string())
        } else {
            let request = match args
                .parent
                .as_deref()
                .map(str::trim)
                .filter(|parent| !parent.is_empty())
            {
                Some(parent) => CreateFolderRequest::child(args.name.clone(), parent),
                None => CreateFolderRequest::root(args.name.clone()),
            };
            AgentRequest::try_from(AgentPayload(&request))
        };
        outcomes.push((entity, command));
    }
    outcomes
}

#[derive(SystemParam)]
struct BookmarkTree<'w, 's> {
    pins: Query<'w, 's, (&'static Uuid, &'static PageMetadata, &'static BookmarkOrder), With<Pin>>,
    root_folders: Query<'w, 's, Entity, (With<Folder>, Without<ChildOf>)>,
    folders: Query<
        'w,
        's,
        (
            &'static Uuid,
            &'static Name,
            Option<&'static Children>,
            Has<Collapsed>,
            &'static BookmarkOrder,
        ),
        With<Folder>,
    >,
    top_level: Query<
        'w,
        's,
        (&'static Uuid, &'static PageMetadata, &'static BookmarkOrder),
        (With<Bookmark>, Without<ChildOf>),
    >,
    bookmarks: Query<
        'w,
        's,
        (&'static Uuid, &'static PageMetadata, &'static BookmarkOrder),
        With<Bookmark>,
    >,
}

impl BookmarkTree<'_, '_> {
    fn folder_node(&self, entity: Entity) -> Option<(u32, AgentBookmarkNode)> {
        let (uuid, name, children, collapsed, order) = self.folders.get(entity).ok()?;
        let mut child_rows: Vec<(u32, AgentBookmarkNode)> = Vec::new();
        if let Some(children) = children {
            for child in children.iter() {
                if let Ok((child_uuid, metadata, child_order)) = self.bookmarks.get(child) {
                    child_rows.push((
                        child_order.0,
                        AgentBookmarkNode::Entry {
                            bookmark: AgentBookmark::new(
                                child_uuid.0.clone(),
                                metadata.url.clone(),
                                metadata.title.clone(),
                                metadata.icon.favicon_url(),
                            ),
                        },
                    ));
                } else if let Some(subfolder) = self.folder_node(child) {
                    child_rows.push(subfolder);
                }
            }
        }
        child_rows.sort_by_key(|(order, _)| *order);
        let children = child_rows.into_iter().map(|(_, node)| node).collect();
        Some((
            order.0,
            AgentBookmarkNode::Folder {
                uuid: uuid.0.clone(),
                name: name.to_string(),
                collapsed,
                children,
            },
        ))
    }

    fn snapshot(&self) -> AgentBookmarks {
        let mut pin_rows: Vec<(u32, AgentBookmark)> = self
            .pins
            .iter()
            .map(|(uuid, metadata, order)| {
                (
                    order.0,
                    AgentBookmark::new(
                        uuid.0.clone(),
                        metadata.url.clone(),
                        metadata.title.clone(),
                        metadata.icon.favicon_url(),
                    ),
                )
            })
            .collect();
        pin_rows.sort_by_key(|(order, _)| *order);
        let pins = pin_rows.into_iter().map(|(_, bookmark)| bookmark).collect();
        let mut roots: Vec<(u32, AgentBookmarkNode)> = Vec::new();
        for entity in &self.root_folders {
            if let Some(folder) = self.folder_node(entity) {
                roots.push(folder);
            }
        }
        for (uuid, metadata, order) in &self.top_level {
            roots.push((
                order.0,
                AgentBookmarkNode::Entry {
                    bookmark: AgentBookmark::new(
                        uuid.0.clone(),
                        metadata.url.clone(),
                        metadata.title.clone(),
                        metadata.icon.favicon_url(),
                    ),
                },
            ));
        }
        roots.sort_by_key(|(order, _)| *order);
        let roots = roots.into_iter().map(|(_, node)| node).collect();
        AgentBookmarks { pins, roots }
    }
}

fn answer_queries(
    mut requests: MessageReader<ToolQueryMessage<AgentBookmarkList>>,
    tree: BookmarkTree,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in requests.read() {
        let result = serde_json::to_string(&tree.snapshot()).map_err(|error| error.to_string());
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request.request_id, result),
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
        app.add_plugins((MinimalPlugins, BookmarkToolPlugin));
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
        app.world_mut().write_message(ToolQueryMessage {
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
