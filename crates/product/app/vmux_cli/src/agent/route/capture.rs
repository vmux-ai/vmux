use super::super::AgentCliSet;
use super::super::BookmarkListFormat;
use super::super::CliResponder;
use super::super::CliToolRequest;
use super::super::SettingsFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value};
use std::path::PathBuf;
use vmux_ecs::cli::CliInvocation;

pub(super) struct CaptureRoutePlugin;

impl Plugin for CaptureRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                bookmark_list,
                bookmark_pin,
                settings_get,
                settings_set,
                screenshot,
                record_stop,
            )
                .in_set(AgentCliSet::Route),
        );
    }
}

#[vmux_feature::cli_command("agent.bookmark.list")]
#[derive(Component)]
struct BookmarkListCommand;

#[vmux_feature::cli_command("agent.bookmark.pin")]
#[derive(Component)]
struct BookmarkPinCommand {
    target: Option<String>,
    uuid: Option<String>,
    url: Option<String>,
    title: Option<String>,
    favicon_url: Option<String>,
}

#[vmux_feature::cli_command("agent.settings.get")]
#[derive(Component)]
struct SettingsGetCommand {
    path: Option<String>,
}

#[vmux_feature::cli_command("agent.settings.set")]
#[derive(Component)]
struct SettingsSetCommand {
    path: String,
    value: String,
    string: bool,
}

#[vmux_feature::cli_command("agent.screenshot")]
#[derive(Component)]
struct ScreenshotCommand {
    target: Option<String>,
    out: Option<String>,
}

#[vmux_feature::cli_command("agent.record.stop")]
#[derive(Component)]
struct RecordStopCommand {
    dir: Option<String>,
    name: Option<String>,
}

fn bookmark_list(
    invocations: Query<(Entity, &CliInvocation), Added<BookmarkListCommand>>,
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

fn bookmark_pin(
    invocations: Query<(Entity, &CliInvocation, &BookmarkPinCommand), Added<BookmarkPinCommand>>,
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

fn settings_get(
    invocations: Query<(Entity, &CliInvocation, &SettingsGetCommand), Added<SettingsGetCommand>>,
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

fn settings_set(
    invocations: Query<(Entity, &CliInvocation, &SettingsSetCommand), Added<SettingsSetCommand>>,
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

fn screenshot(
    invocations: Query<(Entity, &CliInvocation, &ScreenshotCommand), Added<ScreenshotCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        if let Some(target) = &command.target {
            args.insert("target".into(), target.clone().into());
        }
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile.clone(),
            "screenshot",
            Value::Object(args),
        );
        if let Some(out) = &command.out {
            responder.commands.entity(request).insert(CliToolRequest {
                invocation: entity,
                json,
                profile,
                out_path: Some(PathBuf::from(out)),
            });
        }
    }
}

fn record_stop(
    invocations: Query<(Entity, &CliInvocation, &RecordStopCommand), Added<RecordStopCommand>>,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        if let Some(raw) = command
            .dir
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            match CliIo::absolute_path(raw) {
                Ok(dir) => {
                    args.insert("dir".into(), dir.into());
                }
                Err(error) => {
                    responder.fail(entity, json, error);
                    continue;
                }
            }
        }
        if let Some(name) = &command.name {
            args.insert("name".into(), name.clone().into());
        }
        responder.spawn_tool(
            entity,
            json,
            anchor,
            profile,
            "record_stop",
            Value::Object(args),
        );
    }
}
