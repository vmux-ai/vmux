use vmux_api::chat::{ChatToolArgument, ChatToolArgumentValue, ChatToolArguments};

use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn tool_arguments(args: &str) -> ChatToolArguments {
        if args.is_empty() || args == "{}" {
            return ChatToolArguments::None;
        }
        let Ok(mut value) = serde_json::from_str::<serde_json::Value>(args) else {
            return ChatToolArguments::Raw(args.to_string());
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
        match value {
            serde_json::Value::Object(map) if map.is_empty() => ChatToolArguments::None,
            serde_json::Value::Object(map) => ChatToolArguments::Fields(
                map.into_iter()
                    .map(|(name, value)| ChatTurnProjection::tool_argument(name, value))
                    .collect(),
            ),
            value => ChatToolArguments::Value(ChatTurnProjection::tool_argument_value("", value)),
        }
    }

    fn tool_argument(name: String, value: serde_json::Value) -> ChatToolArgument {
        ChatToolArgument {
            label: ChatTurnProjection::tool_argument_label(&name),
            value: ChatTurnProjection::tool_argument_value(&name, value),
            name,
        }
    }

    fn tool_argument_value(name: &str, value: serde_json::Value) -> ChatToolArgumentValue {
        match value {
            serde_json::Value::String(value)
                if ChatTurnProjection::tool_argument_is_path(name, &value) =>
            {
                ChatToolArgumentValue::Path(value)
            }
            serde_json::Value::String(value)
                if matches!(
                    name,
                    "cmd" | "command" | "script" | "patch" | "text" | "content"
                ) || value.contains('\n') =>
            {
                ChatToolArgumentValue::Code(value)
            }
            serde_json::Value::String(value) => ChatToolArgumentValue::Text(value),
            serde_json::Value::Bool(value) => ChatToolArgumentValue::Bool(value),
            serde_json::Value::Number(value) => ChatToolArgumentValue::Number(value.to_string()),
            serde_json::Value::Array(values) => ChatToolArgumentValue::List(
                values
                    .into_iter()
                    .enumerate()
                    .map(|(index, value)| {
                        ChatTurnProjection::tool_argument((index + 1).to_string(), value)
                    })
                    .collect(),
            ),
            serde_json::Value::Object(values) => ChatToolArgumentValue::Object(
                values
                    .into_iter()
                    .map(|(name, value)| ChatTurnProjection::tool_argument(name, value))
                    .collect(),
            ),
            serde_json::Value::Null => ChatToolArgumentValue::Null,
        }
    }

    fn tool_argument_label(name: &str) -> String {
        let mut label = name.replace('_', " ");
        if let Some(first) = label.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        label
    }

    fn tool_argument_is_path(name: &str, value: &str) -> bool {
        matches!(
            name,
            "path" | "file" | "file_path" | "cwd" | "dir" | "directory" | "workdir"
        ) || value.starts_with('/')
    }
}
