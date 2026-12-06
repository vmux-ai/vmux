use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn arguments_read_skill(args: &str) -> bool {
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(args) else {
            return false;
        };
        while let serde_json::Value::Object(map) = &value {
            let Some(arguments) = map.get("arguments") else {
                break;
            };
            if map.contains_key("server") || map.contains_key("tool") || map.contains_key("name") {
                value = arguments.clone();
            } else {
                break;
            }
        }
        ChatTurnProjection::contains_skill_path(&value)
    }

    fn contains_skill_path(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(map) => map.iter().any(|(key, value)| {
                matches!(key.as_str(), "path" | "file" | "file_path" | "filename")
                    && value.as_str().is_some_and(|path| {
                        std::path::Path::new(path)
                            .file_name()
                            .and_then(|name| name.to_str())
                            .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
                    })
                    || ChatTurnProjection::contains_skill_path(value)
            }),
            serde_json::Value::Array(values) => {
                values.iter().any(ChatTurnProjection::contains_skill_path)
            }
            _ => false,
        }
    }

    pub(super) fn tool_file_path(args: &str) -> Option<String> {
        if let Ok(value) = serde_json::from_str(args)
            && let Some(path) = ChatTurnProjection::file_path_from_value(&value)
        {
            return Some(path);
        }
        ChatTurnProjection::file_path_from_text(args)
    }

    fn file_path_from_value(value: &serde_json::Value) -> Option<String> {
        match value {
            serde_json::Value::Object(map) => {
                for key in ["path", "file_path", "filename", "file"] {
                    if let Some(path) = map.get(key).and_then(serde_json::Value::as_str)
                        && !path.trim().is_empty()
                    {
                        return Some(path.to_string());
                    }
                }
                map.values()
                    .find_map(ChatTurnProjection::file_path_from_value)
            }
            serde_json::Value::Array(values) => values
                .iter()
                .find_map(ChatTurnProjection::file_path_from_value),
            serde_json::Value::String(text) => ChatTurnProjection::file_path_from_text(text),
            _ => None,
        }
    }

    fn file_path_from_text(text: &str) -> Option<String> {
        for marker in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
            if let Some(path) = text.lines().find_map(|line| line.strip_prefix(marker)) {
                return Some(path.trim().to_string());
            }
        }
        text.split_whitespace()
            .map(|token| token.trim_matches(['"', '\'', ',', ':', ';', '(', ')']))
            .find(|token| {
                if token.contains("://") {
                    return false;
                }
                let name = token.rsplit('/').next().unwrap_or(token);
                name.rsplit_once('.')
                    .is_some_and(|(_, extension)| !extension.is_empty() && extension.len() <= 12)
            })
            .map(ToOwned::to_owned)
    }
}
