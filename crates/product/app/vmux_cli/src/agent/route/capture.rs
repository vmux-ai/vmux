use super::super::AgentCliSet;
use super::super::BookmarkListFormat;
use super::super::CliResponder;
use super::super::CliToolRequest;
use super::super::SettingsFormat;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::path::PathBuf;
use vmux_ecs::cli::CliInvocation;

pub(super) struct CaptureRoutePlugin;

impl Plugin for CaptureRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (bookmark, bookmark_pin, settings_and_vault, capture).in_set(AgentCliSet::Route),
        );
    }
}

fn bookmark(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.bookmark.")
            || invocation.command == "agent.bookmark.pin"
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.bookmark.list" => {
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_list",
                    Value::Object(args),
                );
                responder
                    .commands
                    .entity(request)
                    .insert(BookmarkListFormat);
            }
            "agent.bookmark.add" => {
                let Some(url) = vmux_ecs::cli::CliInvocationOps(invocation).value("url") else {
                    responder.fail(entity, json, "missing required argument: url".into());
                    continue;
                };
                args.insert("url".into(), url.into());
                for key in ["title", "favicon_url", "folder"] {
                    if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_add",
                    Value::Object(args),
                );
            }
            "agent.bookmark.remove" => {
                let Some(uuid) = vmux_ecs::cli::CliInvocationOps(invocation).value("uuid") else {
                    responder.fail(entity, json, "missing required argument: uuid".into());
                    continue;
                };
                args.insert("uuid".into(), uuid.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_remove",
                    Value::Object(args),
                );
            }
            "agent.bookmark.unpin" => {
                let Some(uuid) = vmux_ecs::cli::CliInvocationOps(invocation).value("uuid") else {
                    responder.fail(entity, json, "missing required argument: uuid".into());
                    continue;
                };
                args.insert("uuid".into(), uuid.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_unpin",
                    Value::Object(args),
                );
            }
            "agent.bookmark.folder_create" => {
                let Some(name) = vmux_ecs::cli::CliInvocationOps(invocation).value("name") else {
                    responder.fail(entity, json, "missing required argument: name".into());
                    continue;
                };
                args.insert("name".into(), name.into());
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "bookmark_folder_create",
                    Value::Object(args),
                );
            }
            other => responder.fail(
                entity,
                json,
                format!("unknown bookmark subcommand: {other}"),
            ),
        }
    }
}

fn bookmark_pin(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.bookmark.pin" {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        let uuid = vmux_ecs::cli::CliInvocationOps(invocation).value("uuid");
        let url = vmux_ecs::cli::CliInvocationOps(invocation).value("url");
        let target = vmux_ecs::cli::CliInvocationOps(invocation).value("target");
        if uuid.is_some() && url.is_some() {
            responder.fail(
                entity,
                json,
                "bookmark pin accepts either --uuid or --url, not both".into(),
            );
            continue;
        }
        if let Some(uuid) = uuid {
            args.insert("uuid".into(), uuid.into());
        } else if let Some(url) = url {
            args.insert("url".into(), url.into());
            for key in ["title", "favicon_url"] {
                if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                    args.insert(key.into(), value.into());
                }
            }
        } else if let Some(target) = target {
            let is_url = target.split_once(':').is_some_and(|(scheme, rest)| {
                !rest.is_empty()
                    && scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                    && scheme.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.')
                    })
            });
            if is_url {
                args.insert("url".into(), target.into());
                for key in ["title", "favicon_url"] {
                    if let Some(value) = vmux_ecs::cli::CliInvocationOps(invocation).value(key) {
                        args.insert(key.into(), value.into());
                    }
                }
            } else {
                args.insert("uuid".into(), target.into());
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

fn settings_and_vault(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !invocation.command.starts_with("agent.settings.")
            && !invocation.command.starts_with("agent.vault.")
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.settings.get" => {
                let path = vmux_ecs::cli::CliInvocationOps(invocation)
                    .value("path")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string);
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "get_settings",
                    Value::Object(args),
                );
                responder
                    .commands
                    .entity(request)
                    .insert(SettingsFormat(path));
            }
            "agent.settings.set" => {
                let (Some(path), Some(raw)) = (
                    vmux_ecs::cli::CliInvocationOps(invocation).value("path"),
                    vmux_ecs::cli::CliInvocationOps(invocation).value("value"),
                ) else {
                    responder.fail(entity, json, "missing required arguments".into());
                    continue;
                };
                let value = if vmux_ecs::cli::CliInvocationOps(invocation).flag("string") {
                    Value::String(raw.to_string())
                } else {
                    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
                };
                args.insert("path".into(), path.into());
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
            "agent.vault.status" => {
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "vault_status",
                    Value::Object(args),
                );
            }
            "agent.vault.open" => {
                if let Some(provider) =
                    vmux_ecs::cli::CliInvocationOps(invocation).value("provider")
                {
                    args.insert("provider".into(), provider.into());
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "open_vault",
                    Value::Object(args),
                );
            }
            other => responder.fail(entity, json, format!("unknown subcommand: {other}")),
        }
    }
}

fn capture(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "agent.screenshot"
            && !invocation.command.starts_with("agent.record.")
        {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let mut args = Map::new();
        match invocation.command.as_str() {
            "agent.screenshot" => {
                if let Some(target) = vmux_ecs::cli::CliInvocationOps(invocation).value("target") {
                    args.insert("target".into(), target.into());
                }
                let request = responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile.clone(),
                    "screenshot",
                    Value::Object(args),
                );
                if let Some(out) = vmux_ecs::cli::CliInvocationOps(invocation).value("out") {
                    responder.commands.entity(request).insert(CliToolRequest {
                        invocation: entity,
                        json,
                        profile,
                        out_path: Some(PathBuf::from(out)),
                    });
                }
            }
            "agent.record.start" => {
                if let Some(target) = vmux_ecs::cli::CliInvocationOps(invocation).value("target") {
                    args.insert("target".into(), target.into());
                }
                if vmux_ecs::cli::CliInvocationOps(invocation).flag("gif") {
                    args.insert("gif".into(), json!(true));
                }
                if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation).value("max_secs") {
                    match raw.parse::<u64>() {
                        Ok(secs) => {
                            args.insert("max_secs".into(), json!(secs));
                        }
                        Err(_) => {
                            responder.fail(
                                entity,
                                json,
                                format!("invalid --max-secs value: {raw}"),
                            );
                            continue;
                        }
                    }
                }
                responder.spawn_tool(
                    entity,
                    json,
                    anchor,
                    profile,
                    "record_start",
                    Value::Object(args),
                );
            }
            "agent.record.stop" => {
                if let Some(raw) = vmux_ecs::cli::CliInvocationOps(invocation)
                    .value("dir")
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
                if let Some(name) = vmux_ecs::cli::CliInvocationOps(invocation).value("name") {
                    args.insert("name".into(), name.into());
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
            other => responder.fail(entity, json, format!("unknown capture subcommand: {other}")),
        }
    }
}
