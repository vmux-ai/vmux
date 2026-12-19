use super::super::AgentCliSet;
use super::super::CliResponder;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value, json};
use vmux_ecs::cli::CliInvocation;

pub(super) struct BrowserRoutePlugin;

impl Plugin for BrowserRoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (navigate, observe, interact).in_set(AgentCliSet::Route),
        );
    }
}

fn navigate(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.browser.navigate"
                | "agent.browser.back"
                | "agent.browser.forward"
                | "agent.browser.history"
                | "agent.browser.install_extension"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let ops = vmux_ecs::cli::CliInvocationOps(invocation);
        let mut args = Map::new();
        if let Some(target) = ops.value("target") {
            args.insert("target".into(), target.into());
        }
        let tool = match invocation.command.as_str() {
            "agent.browser.navigate" => {
                let Some(url) = ops.value("url") else {
                    responder.fail(entity, json, "missing required argument: url".into());
                    continue;
                };
                args.insert("url".into(), url.into());
                "browser_navigate"
            }
            "agent.browser.back" => "browser_go_back",
            "agent.browser.forward" => "browser_go_forward",
            "agent.browser.history" => {
                let Some(query) = ops.value("query") else {
                    responder.fail(entity, json, "missing required argument: query".into());
                    continue;
                };
                args.insert("query".into(), query.into());
                if let Some(limit) = ops.value("limit") {
                    match limit.parse::<u64>() {
                        Ok(parsed) => {
                            args.insert("limit".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --limit value: {limit}"));
                            continue;
                        }
                    }
                }
                "browser_history_search"
            }
            "agent.browser.install_extension" => {
                let Some(source) = ops.value("source") else {
                    responder.fail(entity, json, "missing required argument: source".into());
                    continue;
                };
                args.insert("source".into(), source.into());
                "browser_install_extension"
            }
            _ => continue,
        };
        responder.spawn_tool(entity, json, anchor, profile, tool, Value::Object(args));
    }
}

fn observe(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.browser.snapshot"
                | "agent.browser.read_page"
                | "agent.browser.wait_for"
                | "agent.browser.console"
                | "agent.browser.network"
                | "agent.browser.eval"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let ops = vmux_ecs::cli::CliInvocationOps(invocation);
        let mut args = Map::new();
        if let Some(target) = ops.value("target") {
            args.insert("target".into(), target.into());
        }
        let tool = match invocation.command.as_str() {
            "agent.browser.snapshot" => "browser_snapshot",
            "agent.browser.read_page" => {
                if let Some(raw) = ops.value("max_steps") {
                    match raw.parse::<u8>() {
                        Ok(parsed) => {
                            args.insert("max_steps".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --max-steps: {raw}"));
                            continue;
                        }
                    }
                }
                "browser_read_page"
            }
            "agent.browser.wait_for" => {
                if let Some(text) = ops.value("text") {
                    args.insert("text".into(), text.into());
                }
                if let Some(raw) = ops.value("timeout_ms") {
                    match raw.parse::<u32>() {
                        Ok(parsed) => {
                            args.insert("timeout_ms".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --timeout-ms: {raw}"));
                            continue;
                        }
                    }
                }
                "browser_wait_for"
            }
            "agent.browser.console" => {
                if let Some(level) = ops.value("level") {
                    args.insert("level".into(), level.into());
                }
                if ops.flag("clear") {
                    args.insert("clear".into(), json!(true));
                }
                "browser_console_messages"
            }
            "agent.browser.network" => {
                if let Some(resource_type) = ops.value("resource_type") {
                    args.insert("resource_type".into(), resource_type.into());
                }
                if ops.flag("failed_only") {
                    args.insert("failed_only".into(), json!(true));
                }
                if ops.flag("clear") {
                    args.insert("clear".into(), json!(true));
                }
                "browser_network_requests"
            }
            "agent.browser.eval" => {
                let Some(expression) = ops.value("expression") else {
                    responder.fail(entity, json, "missing required argument: expression".into());
                    continue;
                };
                args.insert("expression".into(), expression.into());
                "browser_evaluate"
            }
            _ => continue,
        };
        responder.spawn_tool(entity, json, anchor, profile, tool, Value::Object(args));
    }
}

fn interact(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut responder: CliResponder,
) {
    for (entity, invocation) in &invocations {
        if !matches!(
            invocation.command.as_str(),
            "agent.browser.scroll"
                | "agent.browser.click"
                | "agent.browser.fill"
                | "agent.browser.press_key"
                | "agent.browser.hover"
                | "agent.browser.select"
        ) {
            continue;
        }
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let ops = vmux_ecs::cli::CliInvocationOps(invocation);
        let mut args = Map::new();
        if let Some(target) = ops.value("target") {
            args.insert("target".into(), target.into());
        }
        if let Some(raw) = ops.value("ref") {
            match raw.parse::<u32>() {
                Ok(parsed) => {
                    args.insert("ref".into(), json!(parsed));
                }
                Err(_) => {
                    responder.fail(entity, json, format!("invalid ref value: {raw}"));
                    continue;
                }
            }
        }
        let tool = match invocation.command.as_str() {
            "agent.browser.scroll" => {
                if let Some(to) = ops.value("to") {
                    args.insert("to".into(), to.into());
                }
                if let Some(delta) = ops.value("delta") {
                    match delta.parse::<i32>() {
                        Ok(parsed) => {
                            args.insert("delta".into(), json!(parsed));
                        }
                        Err(_) => {
                            responder.fail(entity, json, format!("invalid --delta value: {delta}"));
                            continue;
                        }
                    }
                }
                "browser_scroll"
            }
            "agent.browser.click" => "browser_click",
            "agent.browser.fill" => {
                let Some(value) = ops.value("value") else {
                    responder.fail(entity, json, "missing required argument: value".into());
                    continue;
                };
                args.insert("value".into(), value.into());
                if ops.flag("submit") {
                    args.insert("submit".into(), json!(true));
                }
                "browser_fill"
            }
            "agent.browser.press_key" => {
                let Some(key) = ops.value("key") else {
                    responder.fail(entity, json, "missing required argument: key".into());
                    continue;
                };
                args.insert("key".into(), key.into());
                "browser_press_key"
            }
            "agent.browser.hover" => "browser_hover",
            "agent.browser.select" => {
                let Some(value) = ops.value("value") else {
                    responder.fail(entity, json, "missing required argument: value".into());
                    continue;
                };
                args.insert("value".into(), value.into());
                "browser_select"
            }
            _ => continue,
        };
        responder.spawn_tool(entity, json, anchor, profile, tool, Value::Object(args));
    }
}
