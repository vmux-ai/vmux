use std::path::Path;

pub(super) struct ToolArgumentPaths<'a>(pub(super) &'a str);

impl ToolArgumentPaths<'_> {
    pub(super) fn reads_skill(&self) -> bool {
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(self.0) else {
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
        let mut stack = vec![&value];
        while let Some(node) = stack.pop() {
            match node {
                serde_json::Value::Object(map) => {
                    for (key, value) in map {
                        if matches!(key.as_str(), "path" | "file" | "file_path" | "filename")
                            && value.as_str().is_some_and(|path| {
                                Path::new(path)
                                    .file_name()
                                    .and_then(|name| name.to_str())
                                    .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
                            })
                        {
                            return true;
                        }
                        stack.push(value);
                    }
                }
                serde_json::Value::Array(values) => stack.extend(values.iter()),
                _ => {}
            }
        }
        false
    }

    pub(super) fn file_path(&self) -> Option<String> {
        let parsed = serde_json::from_str::<serde_json::Value>(self.0).ok();
        let mut stack: Vec<Result<&serde_json::Value, &str>> = vec![Err(self.0)];
        if let Some(value) = parsed.as_ref() {
            stack.push(Ok(value));
        }
        while let Some(item) = stack.pop() {
            match item {
                Ok(serde_json::Value::Object(map)) => {
                    for key in ["path", "file_path", "filename", "file"] {
                        if let Some(path) = map.get(key).and_then(serde_json::Value::as_str)
                            && !path.trim().is_empty()
                        {
                            return Some(path.to_string());
                        }
                    }
                    stack.extend(map.values().rev().map(Ok));
                }
                Ok(serde_json::Value::Array(values)) => stack.extend(values.iter().rev().map(Ok)),
                Ok(serde_json::Value::String(text)) => stack.push(Err(text.as_str())),
                Ok(_) => {}
                Err(text) => {
                    for marker in ["*** Update File: ", "*** Add File: ", "*** Delete File: "] {
                        if let Some(path) = text.lines().find_map(|line| line.strip_prefix(marker))
                        {
                            return Some(path.trim().to_string());
                        }
                    }
                    if let Some(token) = text
                        .split_whitespace()
                        .map(|token| token.trim_matches(['"', '\'', ',', ':', ';', '(', ')']))
                        .find(|token| {
                            if token.contains("://") {
                                return false;
                            }
                            let name = token.rsplit('/').next().unwrap_or(token);
                            name.rsplit_once('.').is_some_and(|(_, extension)| {
                                !extension.is_empty() && extension.len() <= 12
                            })
                        })
                    {
                        return Some(token.to_owned());
                    }
                }
            }
        }
        None
    }
}
