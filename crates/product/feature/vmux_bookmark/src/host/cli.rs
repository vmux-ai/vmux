use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use serde_json::{Map, Value};
use vmux_api::protocol::{AgentBookmarkNode, AgentBookmarks};
use vmux_ecs::cli::{CliInvocation, CliToolSet};
use vmux_tool::{
    CliEnvAnchor, CliFail, CliPreparedCall, CliRenderedOutput, CliToolCall, CliToolCompleted,
    CliToolSpawn, CompletedCliTool,
};

use crate::cli_commands::AgentBookmarkPin;

pub(super) struct BookmarkCliPlugin;

impl Plugin for BookmarkCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, pin.in_set(CliToolSet::Route))
            .add_systems(Update, format_list.in_set(CliToolSet::Format));
    }
}

fn pin(
    invocations: Populated<(Entity, &CliInvocation, &AgentBookmarkPin), Added<AgentBookmarkPin>>,
    env_anchor: Option<Res<CliEnvAnchor>>,
    mut commands: Commands,
) {
    for (entity, invocation, command) in &invocations {
        let prepared = match CliPreparedCall::try_from((invocation, env_anchor.as_deref())) {
            Ok(prepared) => prepared,
            Err(error) => {
                commands.queue(CliFail::from((entity, error)));
                continue;
            }
        };
        if command.uuid.is_some() && command.url.is_some() {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "bookmark pin accepts either --uuid or --url, not both".into(),
            });
            continue;
        }
        let mut args = Map::new();
        if let Some(uuid) = &command.uuid {
            args.insert("uuid".into(), uuid.clone().into());
        } else if let Some(url) = &command.url {
            args.insert("url".into(), url.clone().into());
            if let Some(title) = &command.title {
                args.insert("title".into(), title.clone().into());
            }
            if let Some(favicon_url) = &command.favicon_url {
                args.insert("favicon_url".into(), favicon_url.clone().into());
            }
        } else if let Some(target) = &command.target {
            let is_url = target.split_once(':').is_some_and(|(scheme, rest)| {
                !rest.is_empty()
                    && scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && scheme.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                    })
            });
            if is_url {
                args.insert("url".into(), target.clone().into());
                if let Some(title) = &command.title {
                    args.insert("title".into(), title.clone().into());
                }
                if let Some(favicon_url) = &command.favicon_url {
                    args.insert("favicon_url".into(), favicon_url.clone().into());
                }
            } else {
                args.insert("uuid".into(), target.clone().into());
            }
        } else {
            commands.queue(CliFail {
                invocation: entity,
                json: prepared.json,
                error: "bookmark pin requires a UUID or URL".into(),
            });
            continue;
        }
        commands.queue(CliToolSpawn {
            invocation: entity,
            command: invocation.command.clone(),
            prepared,
            tool: "bookmark_pin".into(),
            arguments: Value::Object(args),
            fallback: false,
        });
    }
}

fn format_list(
    requests: Populated<(Entity, &CliToolCall, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if request.command != "agent.bookmark.list"
            || request.json
            || completed.image.is_some()
            || completed.command_ok
        {
            continue;
        }
        let rendered = match serde_json::from_str::<AgentBookmarks>(&completed.text) {
            Ok(bookmarks) => {
                let mut lines = Vec::new();
                for pin in &bookmarks.pins {
                    lines.push(format!("pin\t{}\t{}\t{}", pin.uuid, pin.title, pin.url));
                }
                let mut stack: Vec<(usize, &AgentBookmarkNode)> =
                    bookmarks.roots.iter().rev().map(|node| (0, node)).collect();
                while let Some((depth, node)) = stack.pop() {
                    let indent = "  ".repeat(depth);
                    match node {
                        AgentBookmarkNode::Entry { bookmark } => {
                            lines.push(format!(
                                "{indent}bookmark\t{}\t{}\t{}",
                                bookmark.uuid, bookmark.title, bookmark.url
                            ));
                        }
                        AgentBookmarkNode::Folder {
                            uuid,
                            name,
                            children,
                            ..
                        } => {
                            lines.push(format!("{indent}folder\t{uuid}\t{name}"));
                            for child in children.iter().rev() {
                                stack.push((depth + 1, child));
                            }
                        }
                    }
                }
                lines.join("\n")
            }
            Err(_) => completed.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::protocol::AgentBookmark;

    use super::*;

    #[test]
    fn bookmark_list_formats_pins_folders_and_nested_entries_for_plain_cli() {
        let mut app = App::new();
        app.add_plugins(BookmarkCliPlugin);
        let payload = serde_json::to_string(&AgentBookmarks {
            pins: vec![AgentBookmark {
                uuid: "p1".into(),
                url: "https://vmux.ai".into(),
                title: "Home".into(),
                favicon_url: String::new(),
            }],
            roots: vec![AgentBookmarkNode::Folder {
                uuid: "f1".into(),
                name: "Work".into(),
                collapsed: false,
                children: vec![AgentBookmarkNode::Entry {
                    bookmark: AgentBookmark {
                        uuid: "b1".into(),
                        url: "https://docs.rs".into(),
                        title: "Docs".into(),
                        favicon_url: String::new(),
                    },
                }],
            }],
        })
        .unwrap();
        let plain = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.bookmark.list".into(),
                    json: false,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload.clone(),
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        let json = app
            .world_mut()
            .spawn((
                CliToolCall {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.bookmark.list".into(),
                    json: true,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted {
                    text: payload,
                    image: None,
                    command_ok: false,
                },
            ))
            .id();
        app.update();

        assert_eq!(
            app.world().get::<CliRenderedOutput>(plain).unwrap().0,
            Ok("pin\tp1\tHome\thttps://vmux.ai\nfolder\tf1\tWork\n  bookmark\tb1\tDocs\thttps://docs.rs".into())
        );
        assert!(app.world().get::<CliRenderedOutput>(json).is_none());
    }
}
