use serde_json::{Value, json};
use vmux_api::protocol::{AgentBookmarkNode, AgentBookmarks, AgentSpace};

use crate::driver::CliOutcome;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CliFormat {
    Plain,
    SpaceList,
    BookmarkList,
    UiList,
    Run,
    Settings,
}

pub(super) struct CliFormatter;

impl CliFormatter {
    pub(super) fn error_json(message: &str) -> String {
        json!({ "ok": false, "error": message }).to_string()
    }

    pub(super) fn render(
        outcome: &CliOutcome,
        format: CliFormat,
        as_json: bool,
        settings_path: Option<&str>,
    ) -> Result<String, String> {
        if let Some(image) = &outcome.image {
            return Ok(Self::render_image(image, &outcome.text, as_json));
        }
        if outcome.command_ok {
            return Ok(if as_json {
                json!({ "ok": true }).to_string()
            } else {
                "ok".to_string()
            });
        }
        if format == CliFormat::Settings
            && let Some(path) = settings_path
        {
            return Self::render_settings_path(&outcome.text, path, as_json);
        }
        if as_json {
            return Ok(Self::render_json(&outcome.text, format));
        }
        match format {
            CliFormat::SpaceList => Ok(Self::render_spaces(&outcome.text)),
            CliFormat::BookmarkList => Ok(Self::render_bookmarks(&outcome.text)),
            CliFormat::UiList => Ok(Self::render_ui_commands(&outcome.text)),
            CliFormat::Plain | CliFormat::Run | CliFormat::Settings => Ok(outcome.text.clone()),
        }
    }

    fn render_image(
        image: &vmux_api::protocol::AgentImage,
        message: &str,
        as_json: bool,
    ) -> String {
        if as_json {
            return json!({
                "path": image.path,
                "width": image.width,
                "height": image.height,
                "bytes": image.png.len(),
                "message": message,
            })
            .to_string();
        }
        format!(
            "saved {} ({}x{}, {} bytes)",
            image.path,
            image.width,
            image.height,
            image.png.len()
        )
    }

    fn render_json(text: &str, format: CliFormat) -> String {
        if format == CliFormat::Run {
            return Self::parse_run_output(text).to_string();
        }
        if let Ok(value) = serde_json::from_str::<Value>(text) {
            return value.to_string();
        }
        json!({ "ok": true, "result": text }).to_string()
    }

    fn parse_run_output(text: &str) -> Value {
        let mut terminal = None;
        let mut exit = None;
        let mut note = None;
        let mut output = String::new();
        let mut in_output = false;
        for line in text.lines() {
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
        json!({
            "terminal": terminal,
            "exit": exit,
            "note": note,
            "output": output,
        })
    }

    fn render_spaces(raw: &str) -> String {
        let Ok(spaces) = serde_json::from_str::<Vec<AgentSpace>>(raw) else {
            return raw.to_string();
        };
        spaces
            .iter()
            .map(|space| {
                let marker = if space.is_active { "*" } else { " " };
                format!("{marker} {}\t{}\t({})", space.id, space.name, space.profile)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn render_bookmarks(raw: &str) -> String {
        let Ok(bookmarks) = serde_json::from_str::<AgentBookmarks>(raw) else {
            return raw.to_string();
        };
        let mut lines = Vec::new();
        for pin in &bookmarks.pins {
            lines.push(format!("pin\t{}\t{}\t{}", pin.uuid, pin.title, pin.url));
        }
        for node in &bookmarks.roots {
            match node {
                AgentBookmarkNode::Entry { bookmark } => {
                    lines.push(format!(
                        "bookmark\t{}\t{}\t{}",
                        bookmark.uuid, bookmark.title, bookmark.url
                    ));
                }
                AgentBookmarkNode::Folder {
                    uuid,
                    name,
                    children,
                    ..
                } => {
                    lines.push(format!("folder\t{uuid}\t{name}"));
                    for child in children {
                        lines.push(format!(
                            "  bookmark\t{}\t{}\t{}",
                            child.uuid, child.title, child.url
                        ));
                    }
                }
            }
        }
        lines.join("\n")
    }

    fn render_ui_commands(raw: &str) -> String {
        let Ok(Value::Array(commands)) = serde_json::from_str::<Value>(raw) else {
            return raw.to_string();
        };
        let mut lines = Vec::with_capacity(commands.len());
        for command in &commands {
            let Some(name) = command.get("name").and_then(Value::as_str) else {
                continue;
            };
            let description = command
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            lines.push(format!("{name}\t{description}"));
        }
        lines.join("\n")
    }

    fn render_settings_path(raw: &str, path: &str, as_json: bool) -> Result<String, String> {
        let root: Value = serde_json::from_str(raw)
            .map_err(|error| format!("invalid settings snapshot: {error}"))?;
        let selected = Self::lookup_path(&root, path)
            .ok_or_else(|| format!("setting path not found: {path}"))?;
        if as_json {
            return Ok(selected.to_string());
        }
        match selected {
            Value::String(text) => Ok(text.clone()),
            other => serde_json::to_string_pretty(other).map_err(|error| error.to_string()),
        }
    }

    fn lookup_path<'a>(mut current: &'a Value, path: &str) -> Option<&'a Value> {
        for segment in path.split('.') {
            if segment.is_empty() {
                continue;
            }
            let mut rest = segment;
            if let Some((field, bracket)) = rest.split_once('[') {
                if !field.is_empty() {
                    current = current.get(field)?;
                }
                rest = bracket;
                loop {
                    let (index_str, tail) = rest.split_once(']')?;
                    let index = index_str.parse::<usize>().ok()?;
                    current = current.get(index)?;
                    if let Some(next) = tail.strip_prefix('[') {
                        rest = next;
                    } else if tail.is_empty() {
                        break;
                    } else {
                        return None;
                    }
                }
            } else {
                current = current.get(rest)?;
            }
        }
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::AgentImage;

    #[test]
    fn screenshot_formatting_outputs_path_and_metadata_without_base64() {
        let outcome = CliOutcome {
            text: "saved /tmp/shot.png (800×600)".into(),
            image: Some(AgentImage {
                path: "/tmp/shot.png".into(),
                png: vec![137, 80, 78, 71],
                width: 800,
                height: 600,
            }),
            command_ok: false,
        };
        let plain = CliFormatter::render(&outcome, CliFormat::Plain, false, None).unwrap();
        assert_eq!(plain, "saved /tmp/shot.png (800x600, 4 bytes)");

        let json_text = CliFormatter::render(&outcome, CliFormat::Plain, true, None).unwrap();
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
        let outcome = CliOutcome {
            text: r#"{"appearance":{"mode":"dark"},"terminal":{"themes":[{"font_size":14}]}}"#
                .into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            CliFormatter::render(
                &outcome,
                CliFormat::Settings,
                false,
                Some("appearance.mode")
            )
            .unwrap(),
            "dark"
        );
        assert_eq!(
            CliFormatter::render(
                &outcome,
                CliFormat::Settings,
                true,
                Some("terminal.themes[0].font_size"),
            )
            .unwrap(),
            "14"
        );
    }

    #[test]
    fn space_and_ui_list_formatting_produces_concise_default_and_raw_json() {
        let spaces = CliOutcome {
            text: r#"[{"id":"s1","name":"Work","profile":"personal","is_active":true}]"#.into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            CliFormatter::render(&spaces, CliFormat::SpaceList, false, None).unwrap(),
            "* s1\tWork\t(personal)"
        );
        assert!(
            CliFormatter::render(&spaces, CliFormat::SpaceList, true, None)
                .unwrap()
                .starts_with('[')
        );

        let commands = CliOutcome {
            text: r#"[{"name":"browser_reload","description":"Reload","input_schema":{}}]"#.into(),
            image: None,
            command_ok: false,
        };
        assert_eq!(
            CliFormatter::render(&commands, CliFormat::UiList, false, None).unwrap(),
            "browser_reload\tReload"
        );
    }
}
