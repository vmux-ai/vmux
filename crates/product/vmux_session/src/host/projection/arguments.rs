use vmux_api::chat::{ChatToolArgument, ChatToolArgumentValue, ChatToolArguments};

pub(super) struct RawToolArguments<'a>(pub(super) &'a str);

impl From<RawToolArguments<'_>> for ChatToolArguments {
    fn from(raw: RawToolArguments<'_>) -> Self {
        let args = raw.0;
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
                    .map(|(name, value)| ChatToolArgument::from(JsonToolArgument { name, value }))
                    .collect(),
            ),
            value => ChatToolArguments::Value(ChatToolArgumentValue::from(JsonToolArgument {
                name: String::new(),
                value,
            })),
        }
    }
}

struct JsonToolArgument {
    name: String,
    value: serde_json::Value,
}

impl From<JsonToolArgument> for ChatToolArgument {
    fn from(arg: JsonToolArgument) -> Self {
        let mut label = arg.name.replace('_', " ");
        if let Some(first) = label.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        let name = arg.name;
        let value = ChatToolArgumentValue::from(JsonToolArgument {
            name: name.clone(),
            value: arg.value,
        });
        Self { label, value, name }
    }
}

impl From<JsonToolArgument> for ChatToolArgumentValue {
    fn from(arg: JsonToolArgument) -> Self {
        let name = arg.name.as_str();
        match arg.value {
            serde_json::Value::String(value)
                if matches!(
                    name,
                    "path" | "file" | "file_path" | "cwd" | "dir" | "directory" | "workdir"
                ) || value.starts_with('/') =>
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
                        ChatToolArgument::from(JsonToolArgument {
                            name: (index + 1).to_string(),
                            value,
                        })
                    })
                    .collect(),
            ),
            serde_json::Value::Object(values) => ChatToolArgumentValue::Object(
                values
                    .into_iter()
                    .map(|(name, value)| ChatToolArgument::from(JsonToolArgument { name, value }))
                    .collect(),
            ),
            serde_json::Value::Null => ChatToolArgumentValue::Null,
        }
    }
}
