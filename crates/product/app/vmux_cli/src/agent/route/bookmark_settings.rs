use super::super::AgentCliSet;
use super::super::BookmarkListFormat;
use super::super::CliResponder;
use super::super::SettingsFormat;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value};
use vmux_app::bookmark::cli_commands::{AgentBookmarkList, AgentBookmarkPin};
use vmux_app::setting::cli_commands::{AgentSettingsGet, AgentSettingsSet};
use vmux_ecs::cli::CliInvocation;

pub(super) struct BookmarkSettingsPlugin;

impl Plugin for BookmarkSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (list_bookmarks, pin_bookmark, get_settings, set_settings).in_set(AgentCliSet::Route),
        );
    }
}

fn list_bookmarks(
    invocations: Query<(Entity, &CliInvocation), Added<AgentBookmarkList>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "bookmark_list",
            Value::Object(Map::new()),
        );
        responder
            .commands
            .entity(request)
            .insert(BookmarkListFormat);
    }
}

fn pin_bookmark(
    invocations: Query<(Entity, &CliInvocation, &AgentBookmarkPin), Added<AgentBookmarkPin>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        if command.uuid.is_some() && command.url.is_some() {
            responder.fail(
                entity,
                json,
                "bookmark pin accepts either --uuid or --url, not both".into(),
            );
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
            responder.fail(entity, json, "bookmark pin requires a UUID or URL".into());
            continue;
        }
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "bookmark_pin",
            Value::Object(args),
        );
    }
}

fn get_settings(
    invocations: Query<(Entity, &CliInvocation, &AgentSettingsGet), Added<AgentSettingsGet>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let path = command
            .path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "get_settings",
            Value::Object(Map::new()),
        );
        responder
            .commands
            .entity(request)
            .insert(SettingsFormat(path));
    }
}

fn set_settings(
    invocations: Query<(Entity, &CliInvocation, &AgentSettingsSet), Added<AgentSettingsSet>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let value = if command.string {
            Value::String(command.value.clone())
        } else {
            serde_json::from_str(&command.value)
                .unwrap_or_else(|_| Value::String(command.value.clone()))
        };
        let mut args = Map::new();
        args.insert("path".into(), command.path.clone().into());
        args.insert("value".into(), value);
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "update_settings",
            Value::Object(args),
        );
    }
}
