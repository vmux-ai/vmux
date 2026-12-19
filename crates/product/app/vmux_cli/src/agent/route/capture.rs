use super::super::AgentCliSet;
use super::super::CliResponder;
use super::super::CliToolRequest;
use crate::driver::CliIo;
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Map, Value};
use std::path::PathBuf;
use vmux_app::input::cli_commands::{AgentRecordStop, AgentScreenshot};
use vmux_app::simulator::cli_commands::AgentSimulatorScreenshot;
use vmux_ecs::cli::CliInvocation;

pub(super) struct CaptureCliPlugin;

impl Plugin for CaptureCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (screenshot, stop_recording, simulator_screenshot).in_set(AgentCliSet::Route),
        );
    }
}

fn screenshot(
    invocations: Query<(Entity, &CliInvocation, &AgentScreenshot), Added<AgentScreenshot>>,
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

fn stop_recording(
    invocations: Query<(Entity, &CliInvocation, &AgentRecordStop), Added<AgentRecordStop>>,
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

fn simulator_screenshot(
    invocations: Query<
        (Entity, &CliInvocation, &AgentSimulatorScreenshot),
        Added<AgentSimulatorScreenshot>,
    >,
    mut responder: CliResponder,
) {
    for (entity, invocation, command) in &invocations {
        let Some((json, anchor, profile)) = responder.prepare(entity, invocation) else {
            continue;
        };
        let request = responder.spawn_tool(
            entity,
            json,
            anchor,
            profile.clone(),
            "simulator_screenshot",
            Value::Object(Map::new()),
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
