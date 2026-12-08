use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_api::protocol::{AgentBookmarkNode, AgentBookmarks, AgentSpace};

use super::{
    AgentCliSet, BookmarkListFormat, CliRenderedOutput, CliToolCompleted, CliToolRequest,
    RunFormat, SettingsFormat, SpaceListFormat, UiListFormat,
};

pub(super) struct FormatPlugin;

impl Plugin for FormatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    image,
                    command_ok,
                    settings,
                    run,
                    spaces,
                    bookmarks,
                    ui_commands,
                ),
                bevy_ecs::schedule::ApplyDeferred,
                plain,
            )
                .chain()
                .in_set(AgentCliSet::Format),
        );
    }
}

type CompletedRequests<'w, 's, F = ()> = Query<
    'w,
    's,
    (Entity, &'static CliToolRequest, &'static CliToolCompleted),
    (Added<CliToolCompleted>, Without<CliRenderedOutput>, F),
>;

type CompletedSettings<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliToolRequest,
        &'static CliToolCompleted,
        &'static SettingsFormat,
    ),
    (Added<CliToolCompleted>, Without<CliRenderedOutput>),
>;

fn image(requests: CompletedRequests, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        let Some(image) = &completed.0.image else {
            continue;
        };
        let rendered = if request.json {
            json!({
                "path": image.path,
                "width": image.width,
                "height": image.height,
                "bytes": image.png.len(),
                "message": completed.0.text,
            })
            .to_string()
        } else {
            format!(
                "saved {} ({}x{}, {} bytes)",
                image.path,
                image.width,
                image.height,
                image.png.len()
            )
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn command_ok(requests: CompletedRequests, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if completed.0.image.is_some() || !completed.0.command_ok {
            continue;
        }
        let rendered = if request.json {
            json!({ "ok": true }).to_string()
        } else {
            "ok".to_string()
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn settings(requests: CompletedSettings, mut commands: Commands) {
    for (entity, request, completed, settings) in &requests {
        if completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let Some(path) = settings.0.as_deref() else {
            continue;
        };
        let result = serde_json::from_str::<Value>(&completed.0.text)
            .map_err(|error| format!("invalid settings snapshot: {error}"))
            .and_then(|root| {
                let mut current = &root;
                for segment in path.split('.') {
                    if segment.is_empty() {
                        continue;
                    }
                    if let Some((field, bracket)) = segment.split_once('[') {
                        if !field.is_empty() {
                            let Some(next) = current.get(field) else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            current = next;
                        }
                        let mut rest = bracket;
                        loop {
                            let Some((index_str, tail)) = rest.split_once(']') else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            let Ok(index) = index_str.parse::<usize>() else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            let Some(next) = current.get(index) else {
                                return Err(format!("setting path not found: {path}"));
                            };
                            current = next;
                            if let Some(next_rest) = tail.strip_prefix('[') {
                                rest = next_rest;
                            } else if tail.is_empty() {
                                break;
                            } else {
                                return Err(format!("setting path not found: {path}"));
                            }
                        }
                    } else {
                        let Some(next) = current.get(segment) else {
                            return Err(format!("setting path not found: {path}"));
                        };
                        current = next;
                    }
                }
                if request.json {
                    return Ok(current.to_string());
                }
                match current {
                    Value::String(text) => Ok(text.clone()),
                    other => serde_json::to_string_pretty(other).map_err(|error| error.to_string()),
                }
            });
        commands.entity(entity).insert(CliRenderedOutput(result));
    }
}

fn run(requests: CompletedRequests<With<RunFormat>>, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if !request.json || completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let mut terminal = None;
        let mut exit = None;
        let mut note = None;
        let mut output = String::new();
        let mut in_output = false;
        for line in completed.0.text.lines() {
            if in_output {
                if !output.is_empty() {
                    output.push('\n');
                }
                output.push_str(line);
                continue;
            }
            if let Some(value) = line.strip_prefix("terminal: ") {
                terminal = Some(value.trim().to_string());
            } else if let Some(value) = line.strip_prefix("exit: ") {
                exit = value.trim().parse::<i32>().ok();
            } else if let Some(value) = line.strip_prefix("note: ") {
                note = Some(value.trim().to_string());
            } else if line == "output:" {
                in_output = true;
            }
        }
        let rendered = json!({
            "terminal": terminal,
            "exit": exit,
            "note": note,
            "output": output,
        })
        .to_string();
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn spaces(requests: CompletedRequests<With<SpaceListFormat>>, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if request.json || completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let rendered = match serde_json::from_str::<Vec<AgentSpace>>(&completed.0.text) {
            Ok(spaces) => spaces
                .iter()
                .map(|space| {
                    let marker = if space.is_active { "*" } else { " " };
                    format!("{marker} {}\t{}\t({})", space.id, space.name, space.profile)
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Err(_) => completed.0.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn bookmarks(requests: CompletedRequests<With<BookmarkListFormat>>, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if request.json || completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let rendered = match serde_json::from_str::<AgentBookmarks>(&completed.0.text) {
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
            Err(_) => completed.0.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn ui_commands(requests: CompletedRequests<With<UiListFormat>>, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if request.json || completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let rendered = match serde_json::from_str::<Value>(&completed.0.text) {
            Ok(Value::Array(items)) => {
                let mut lines = Vec::with_capacity(items.len());
                for item in &items {
                    let Some(name) = item.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    let description = item
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    lines.push(format!("{name}\t{description}"));
                }
                lines.join("\n")
            }
            _ => completed.0.text.clone(),
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

fn plain(requests: CompletedRequests, mut commands: Commands) {
    for (entity, request, completed) in &requests {
        if completed.0.image.is_some() || completed.0.command_ok {
            continue;
        }
        let rendered = if request.json {
            match serde_json::from_str::<Value>(&completed.0.text) {
                Ok(value) => value.to_string(),
                Err(_) => json!({ "ok": true, "result": completed.0.text }).to_string(),
            }
        } else {
            completed.0.text.clone()
        };
        commands
            .entity(entity)
            .insert(CliRenderedOutput(Ok(rendered)));
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::protocol::AgentImage;

    use super::*;
    use crate::driver::CliOutcome;

    fn render_entity(
        outcome: CliOutcome,
        json: bool,
        extra: impl Bundle,
    ) -> Result<String, String> {
        let mut app = App::new();
        app.add_plugins(FormatPlugin);
        let entity = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    json,
                    profile: None,
                    out_path: None,
                },
                CliToolCompleted(outcome),
                extra,
            ))
            .id();
        app.update();
        app.world()
            .get::<CliRenderedOutput>(entity)
            .unwrap()
            .0
            .clone()
    }

    #[test]
    fn screenshot_formatting_outputs_path_and_metadata_without_base64() {
        let outcome = || CliOutcome {
            text: "saved /tmp/shot.png (800×600)".into(),
            image: Some(AgentImage {
                path: "/tmp/shot.png".into(),
                png: vec![137, 80, 78, 71],
                width: 800,
                height: 600,
            }),
            command_ok: false,
        };
        let plain = render_entity(outcome(), false, ()).unwrap();
        assert_eq!(plain, "saved /tmp/shot.png (800x600, 4 bytes)");

        let json_text = render_entity(outcome(), true, ()).unwrap();
        let value: Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(value["path"], "/tmp/shot.png");
        assert_eq!(value["width"], 800);
        assert_eq!(value["height"], 600);
        assert_eq!(value["bytes"], 4);
        assert!(value.get("png").is_none());
        assert!(value.get("data").is_none());
    }

    #[test]
    fn settings_dot_path_extracts_nested_array_items() {
        let outcome = || CliOutcome {
            text: r#"{"appearance":{"mode":"dark"},"terminal":{"themes":[{"font_size":14}]}}"#
                .into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            render_entity(
                outcome(),
                false,
                SettingsFormat(Some("appearance.mode".into())),
            )
            .unwrap(),
            "dark"
        );
        assert_eq!(
            render_entity(
                outcome(),
                true,
                SettingsFormat(Some("terminal.themes[0].font_size".into())),
            )
            .unwrap(),
            "14"
        );
    }

    #[test]
    fn space_and_ui_list_formatting_produces_concise_default_and_raw_json() {
        let spaces = || CliOutcome {
            text: r#"[{"id":"s1","name":"Work","profile":"personal","is_active":true}]"#.into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            render_entity(spaces(), false, SpaceListFormat).unwrap(),
            "* s1\tWork\t(personal)"
        );
        assert!(
            render_entity(spaces(), true, SpaceListFormat)
                .unwrap()
                .starts_with('[')
        );

        let commands = CliOutcome {
            text: r#"[{"name":"browser_reload","description":"Reload","input_schema":{}}]"#.into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            render_entity(commands, false, UiListFormat).unwrap(),
            "browser_reload\tReload"
        );
    }
}
