use vmux_api::session::{AssistantBlock, Message, ToolKind};
use vmux_contract::session::history::Received;

pub(super) use self::file::FileConversation;
pub(super) use self::process::{ProcessReader, ReadResult, SessionFileId, SessionFiles};

mod file;
mod process;

struct ContentBlocks {
    text: Vec<String>,
    blocks: Vec<AssistantBlock>,
    results: Vec<Message>,
}

impl From<&serde_json::Value> for ContentBlocks {
    fn from(content: &serde_json::Value) -> Self {
        let mut out = Self {
            text: Vec::new(),
            blocks: Vec::new(),
            results: Vec::new(),
        };
        if let Some(value) = content.as_str() {
            out.text.push(value.to_string());
        }
        let Some(values) = content.as_array() else {
            return out;
        };
        for block in values {
            match block
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
            {
                "text" | "input_text" | "output_text" => {
                    if let Some(value) = block.get("text").and_then(serde_json::Value::as_str) {
                        out.text.push(value.to_string());
                    }
                }
                "thinking" => {
                    if let Some(value) = block.get("thinking").and_then(serde_json::Value::as_str) {
                        out.blocks.push(AssistantBlock::Thinking(value.into()));
                    }
                }
                "tool_use" => {
                    out.blocks.push(AssistantBlock::ToolUse {
                        call_id: block
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .into(),
                        name: block
                            .get("name")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .into(),
                        args: block
                            .get("input")
                            .map(serde_json::Value::to_string)
                            .unwrap_or_else(|| "{}".into()),
                        kind: None,
                        parent_call_id: None,
                    });
                }
                "tool_result" => out.results.push(Message::ToolResult {
                    call_id: block
                        .get("tool_use_id")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .into(),
                    content: block
                        .get("content")
                        .map(|value| JsonText::new(value).text())
                        .unwrap_or_default(),
                    is_error: block
                        .get("is_error")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false),
                }),
                _ => {}
            }
        }
        out
    }
}

struct ToolCalls<'a>(&'a serde_json::Value);

impl From<ToolCalls<'_>> for Vec<AssistantBlock> {
    fn from(message: ToolCalls<'_>) -> Self {
        let Some(calls) = message
            .0
            .get("tool_calls")
            .and_then(serde_json::Value::as_array)
        else {
            return Vec::new();
        };
        let mut blocks = Vec::new();
        for call in calls {
            let function = call.get("function").unwrap_or(call);
            let arguments = function
                .get("arguments")
                .map(|value| {
                    value
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| value.to_string())
                })
                .unwrap_or_else(|| "{}".into());
            blocks.push(AssistantBlock::ToolUse {
                call_id: call
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .into(),
                name: function
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .into(),
                args: arguments,
                kind: None,
                parent_call_id: None,
            });
        }
        blocks
    }
}

pub(super) struct ChatLine<'a>(pub(super) &'a str);

pub(super) struct ChatJson<'a>(pub(super) &'a serde_json::Value);

impl From<ChatJson<'_>> for Vec<Message> {
    fn from(json: ChatJson<'_>) -> Self {
        let value = json.0;
        if value.get("isMeta").and_then(serde_json::Value::as_bool) == Some(true)
            || value
                .get("isSidechain")
                .and_then(serde_json::Value::as_bool)
                == Some(true)
            || value.get("injected").and_then(serde_json::Value::as_bool) == Some(true)
                && value.get("manual_shell").is_none()
        {
            return Vec::new();
        }
        let message = value
            .get("message")
            .filter(|message| message.is_object())
            .unwrap_or(value);
        let role = message
            .get("role")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let content = message
            .get("userDisplayContent")
            .filter(|content| !content.is_null())
            .or_else(|| message.get("content"));
        let mut text = Vec::new();
        let mut blocks = Vec::new();
        let mut results = Vec::new();
        if let Some(reasoning) = message
            .get("reasoning_content")
            .and_then(serde_json::Value::as_str)
            && !reasoning.is_empty()
        {
            blocks.push(AssistantBlock::Thinking(reasoning.into()));
        }
        if let Some(content) = content {
            let decoded = ContentBlocks::from(content);
            text.extend(decoded.text);
            blocks.extend(decoded.blocks);
            results.extend(decoded.results);
        }
        blocks.extend(Vec::<AssistantBlock>::from(ToolCalls(message)));
        let text = text.join("\n");
        let mut messages = Vec::new();
        match role {
            "user" if !text.is_empty() || results.is_empty() => messages.push(Message::user(text)),
            "assistant" => {
                if !text.is_empty() {
                    blocks.insert(0, AssistantBlock::Text(text));
                }
                if !blocks.is_empty() {
                    messages.push(Message::Assistant { blocks });
                }
            }
            "tool" => messages.push(Message::ToolResult {
                call_id: message
                    .get("tool_call_id")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .into(),
                content: content
                    .map(|value| JsonText::new(value).text())
                    .unwrap_or_default(),
                is_error: message
                    .get("is_error")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false),
            }),
            _ => {}
        }
        messages.extend(results);
        messages
    }
}

impl From<ChatJson<'_>> for Received {
    fn from(json: ChatJson<'_>) -> Self {
        let Some(entries) = json.0.as_array() else {
            return Received::messages(Vec::new(), false);
        };
        let mut history = Received::messages(Vec::new(), false);
        for entry in entries {
            let Some(id) = entry.get("id").and_then(serde_json::Value::as_str) else {
                continue;
            };
            match entry.get("type").and_then(serde_json::Value::as_str) {
                Some("message") => {
                    for (index, message) in Vec::<Message>::from(ChatJson(entry))
                        .into_iter()
                        .enumerate()
                    {
                        history
                            .entries
                            .push((Some(format!("{id}/message/{index}")), message));
                    }
                }
                Some("reasoning") => {
                    let text = entry
                        .get("text")
                        .or_else(|| entry.get("summary"))
                        .map(|value| JsonText::new(value).text())
                        .unwrap_or_default();
                    if !text.is_empty() {
                        history.entries.push((
                            Some(id.into()),
                            Message::Assistant {
                                blocks: vec![AssistantBlock::Thinking(text)],
                            },
                        ));
                    }
                }
                Some("effect") => {
                    let empty = serde_json::Value::Null;
                    let detail = entry.get("detail").unwrap_or(&empty);
                    let state = entry.get("state").unwrap_or(&empty);
                    let name = detail
                        .get("toolName")
                        .or_else(|| entry.get("title"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("tool");
                    let tool_kind = match detail.get("kind").and_then(serde_json::Value::as_str) {
                        Some("shell") => Some(ToolKind::Execute),
                        Some("file_read") => Some(ToolKind::Read),
                        Some("file_search") => Some(ToolKind::Search),
                        Some("file_edit" | "file_write") => Some(ToolKind::Edit),
                        _ => None,
                    };
                    history.entries.push((
                        Some(format!("{id}/use")),
                        Message::Assistant {
                            blocks: vec![AssistantBlock::ToolUse {
                                call_id: id.into(),
                                name: name.into(),
                                args: detail
                                    .get("input")
                                    .map(serde_json::Value::to_string)
                                    .unwrap_or_else(|| "{}".into()),
                                kind: tool_kind,
                                parent_call_id: None,
                            }],
                        },
                    ));
                    let status = state
                        .get("status")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default();
                    if matches!(status, "completed" | "failed" | "cancelled" | "skipped") {
                        let output = state
                            .get("outputText")
                            .filter(|value| !value.is_null())
                            .or_else(|| state.get("output"))
                            .or_else(|| state.get("error"));
                        history.entries.push((
                            Some(format!("{id}/result")),
                            Message::ToolResult {
                                call_id: id.into(),
                                content: output
                                    .map(|value| JsonText::new(value).text())
                                    .unwrap_or_default(),
                                is_error: matches!(status, "failed" | "cancelled"),
                            },
                        ));
                    }
                }
                _ => {}
            }
        }
        history
    }
}

impl From<ChatLine<'_>> for Vec<Message> {
    fn from(line: ChatLine<'_>) -> Self {
        let Ok(value) = serde_json::from_str(line.0) else {
            return Vec::new();
        };
        Vec::from(ChatJson(&value))
    }
}

pub(super) struct JsonText<'a>(&'a serde_json::Value);

impl<'a> JsonText<'a> {
    pub(super) fn new(value: &'a serde_json::Value) -> Self {
        Self(value)
    }

    pub(super) fn text(&self) -> String {
        match self.0 {
            serde_json::Value::String(text) => text.clone(),
            serde_json::Value::Array(items) => items
                .iter()
                .map(Self::new)
                .map(|value| value.text())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n"),
            serde_json::Value::Object(values) => values
                .get("text")
                .or_else(|| values.get("content"))
                .map(Self::new)
                .map(|value| value.text())
                .filter(|text| !text.is_empty())
                .unwrap_or_else(|| serde_json::to_string(self.0).unwrap_or_default()),
            serde_json::Value::Number(_) | serde_json::Value::Bool(_) => self.0.to_string(),
            serde_json::Value::Null => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};

    use super::*;
    use crate::host::external::PROVIDER_READ_LIMIT;

    #[test]
    fn a_page_aligned_with_the_first_prompt_keeps_it_through_ignored_records() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.jsonl");
        let prompt = "{\"role\":\"user\",\"content\":\"First prompt\"}\n";
        let answer = "{\"role\":\"assistant\",\"content\":\"Latest answer\"}\n";
        let head = "{\"isMeta\":true,\"padding\":\"";
        let end = "\"}\n";
        let filler = "x"
            .repeat(FileConversation::TAIL_BYTES as usize - prompt.len() - head.len() - end.len());
        std::fs::write(&path, format!("{{}}\n{prompt}{head}{filler}{end}{answer}")).unwrap();
        let mut read = FileConversation::new(&path)
            .read(None, None, FileConversation::TAIL_BYTES, |line| {
                Vec::from(ChatLine(line))
            })
            .unwrap();
        let mut found = read.messages();
        while let Some(boundary) = read.history.file.as_ref().and_then(|file| file.before) {
            read = FileConversation::new(&path)
                .before(boundary, None, |line| Vec::from(ChatLine(line)))
                .unwrap();
            found.extend(read.messages());
        }
        assert!(found.contains(&Message::user("First prompt")));
    }

    #[test]
    fn an_incremental_chunk_boundary_keeps_a_partial_jsonl_message() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.jsonl");
        std::fs::write(&path, "{\"role\":\"user\",\"content\":\"Original\"}\n").unwrap();
        let original = FileConversation::new(&path)
            .read(None, None, FileConversation::TAIL_BYTES, |line| {
                Vec::from(ChatLine(line))
            })
            .unwrap();
        let expected = "A normal message crossing the bounded read window".repeat(8);
        let record = format!(
            "{{\"role\":\"user\",\"content\":{}}}\n",
            serde_json::to_string(&expected).unwrap()
        );
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(&vec![b'x'; FileConversation::TAIL_BYTES as usize - 65])
            .unwrap();
        file.write_all(b"\n").unwrap();
        file.write_all(record.as_bytes()).unwrap();
        file.write_all(b"{\"role\":\"assistant\",\"content\":\"Final answer\"}\n")
            .unwrap();
        drop(file);
        let mut read = original;
        let mut messages = Vec::new();
        for _ in 0..4 {
            let next = FileConversation::new(&path)
                .read(
                    Some(read.cursor),
                    read.history.file.as_ref(),
                    FileConversation::TAIL_BYTES,
                    |line| Vec::from(ChatLine(line)),
                )
                .unwrap();
            messages.extend(next.messages());
            assert!(next.cursor > read.cursor);
            let complete = next.complete;
            read = next;
            if complete {
                break;
            }
        }
        assert!(read.complete);
        assert_eq!(
            messages,
            [
                Message::user(expected),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("Final answer".into())]
                }
            ]
        );
    }

    #[test]
    fn a_large_append_keeps_reading_from_the_accepted_cursor() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.jsonl");
        std::fs::write(&path, "{\"role\":\"user\",\"content\":\"Original\"}\n").unwrap();
        let original = FileConversation::new(&path)
            .read(None, None, FileConversation::TAIL_BYTES, |line| {
                Vec::from(ChatLine(line))
            })
            .unwrap();
        let mut file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        let length = original.cursor + PROVIDER_READ_LIMIT as u64 + 1024;
        file.set_len(length).unwrap();
        file.seek(SeekFrom::Start(original.cursor)).unwrap();
        file.write_all(b"{\"role\":\"user\",\"content\":\"New request\"}\n")
            .unwrap();
        file.seek(SeekFrom::Start(length - 1)).unwrap();
        file.write_all(b"\n").unwrap();
        let read = FileConversation::new(&path)
            .read(
                Some(original.cursor),
                original.history.file.as_ref(),
                FileConversation::TAIL_BYTES,
                |line| Vec::from(ChatLine(line)),
            )
            .unwrap();
        assert!(!read.history.tail);
        assert_eq!(read.messages(), [Message::user("New request")]);
        assert!(read.cursor > original.cursor && read.cursor < length);
    }
}
