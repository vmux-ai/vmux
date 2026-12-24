use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::{Value, json};
use vmux_tool::{
    CliRenderedOutput, CliToolCompleted, CliToolRequest, CliToolSet, CompletedCliTool,
};

pub(super) struct FormatPlugin;

impl Plugin for FormatPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (image, command_ok, plain).in_set(CliToolSet::FormatFallback),
        );
    }
}

fn image(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        let Some(image) = &completed.image else {
            continue;
        };
        let rendered = if request.json {
            json!({
                "path": image.path,
                "width": image.width,
                "height": image.height,
                "bytes": image.png.len(),
                "message": completed.text,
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

fn command_ok(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if completed.image.is_some() || !completed.command_ok {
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

fn plain(
    requests: Query<(Entity, &CliToolRequest, &CliToolCompleted), CompletedCliTool>,
    mut commands: Commands,
) {
    for (entity, request, completed) in &requests {
        if completed.image.is_some() || completed.command_ok {
            continue;
        }
        let rendered = if request.json {
            match serde_json::from_str::<Value>(&completed.text) {
                Ok(value) => value.to_string(),
                Err(_) => json!({ "ok": true, "result": completed.text }).to_string(),
            }
        } else {
            completed.text.clone()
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

    fn render_entity(completed: CliToolCompleted, json: bool) -> Result<String, String> {
        let mut app = App::new();
        app.add_plugins(FormatPlugin);
        let entity = app
            .world_mut()
            .spawn((
                CliToolRequest {
                    invocation: Entity::PLACEHOLDER,
                    command: "agent.sample".into(),
                    json,
                    profile: None,
                    out_path: None,
                },
                completed,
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
        let outcome = || CliToolCompleted {
            text: "saved /tmp/shot.png (800×600)".into(),
            image: Some(AgentImage {
                path: "/tmp/shot.png".into(),
                png: vec![137, 80, 78, 71],
                width: 800,
                height: 600,
            }),
            command_ok: false,
        };
        let plain = render_entity(outcome(), false).unwrap();
        assert_eq!(plain, "saved /tmp/shot.png (800x600, 4 bytes)");

        let json_text = render_entity(outcome(), true).unwrap();
        let value: Value = serde_json::from_str(&json_text).unwrap();
        assert_eq!(value["path"], "/tmp/shot.png");
        assert_eq!(value["width"], 800);
        assert_eq!(value["height"], 600);
        assert_eq!(value["bytes"], 4);
        assert!(value.get("png").is_none());
        assert!(value.get("data").is_none());
    }

    #[test]
    fn command_ok_and_plain_format_generic_outcomes() {
        let ok = || CliToolCompleted {
            text: String::new(),
            image: None,
            command_ok: true,
        };
        assert_eq!(render_entity(ok(), false).unwrap(), "ok");
        assert_eq!(render_entity(ok(), true).unwrap(), r#"{"ok":true}"#);

        let text = || CliToolCompleted {
            text: "hello".into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(render_entity(text(), false).unwrap(), "hello");
        assert_eq!(
            render_entity(text(), true).unwrap(),
            r#"{"ok":true,"result":"hello"}"#
        );
    }
}
