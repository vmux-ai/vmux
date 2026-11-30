use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use vmux_api::session::{AgentAttachment, AssistantBlock, Message};
use vmux_session::SourceUpdatedAt;

use super::conversation::{Decoder as ConversationDecoder, JsonText};
pub(super) use crate::driver::codex::{ArchiveFailure, Reader};

pub(crate) struct RolloutActivity {
    sid: String,
    updated_at: i64,
}

impl RolloutActivity {
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let metadata = crate::driver::fs::ExternalFsIo::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        let start = stem.len().checked_sub(36)?;
        let sid = stem.get(start..)?.to_string();
        let updated_at = metadata
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Some(Self { sid, updated_at })
    }

    pub(crate) fn sid(&self) -> &str {
        &self.sid
    }

    pub(crate) fn updated_at(&self) -> SourceUpdatedAt {
        SourceUpdatedAt(self.updated_at)
    }
}

#[derive(Deserialize)]
struct CodexConversationLine {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexConversationPayload,
}

pub(crate) struct CodexConversationDecoder;

impl ConversationDecoder for CodexConversationDecoder {
    fn messages(&mut self, line: &str) -> Vec<Message> {
        let Ok(decoded) = serde_json::from_str::<CodexConversationLine>(line) else {
            return Vec::new();
        };
        decoded
            .message(ConversationIdentity::of(line))
            .into_iter()
            .collect()
    }
}

struct ConversationIdentity;

impl ConversationIdentity {
    fn of(line: &str) -> String {
        let mut hasher = DefaultHasher::new();
        line.hash(&mut hasher);
        format!("codex-history-{:016x}", hasher.finish())
    }
}

impl CodexConversationLine {
    fn message(self, fallback_id: String) -> Option<Message> {
        if self.kind != "response_item" {
            return None;
        }
        match self.payload.kind.as_str() {
            "message" => self.payload.visible_message(),
            "custom_tool_call" => self.payload.tool_use(&self.payload.input),
            "function_call" => self.payload.tool_use(&self.payload.arguments),
            "custom_tool_call_output" | "function_call_output" => self.payload.tool_result(),
            "web_search_call" => self.payload.web_search(fallback_id),
            "reasoning" => self.payload.reasoning_message(),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
struct CodexConversationPayload {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    content: Vec<CodexConversationContent>,
    #[serde(default)]
    summary: Vec<CodexConversationContent>,
    #[serde(default)]
    call_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    arguments: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    output: serde_json::Value,
    #[serde(default)]
    action: serde_json::Value,
    #[serde(default)]
    status: String,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    internal_chat_message_metadata_passthrough: Option<CodexMessageMetadata>,
}

impl CodexConversationPayload {
    fn visible_message(&self) -> Option<Message> {
        match self.role.as_str() {
            "user" => self.user_message(),
            "assistant" => self.assistant_message(),
            _ => None,
        }
    }

    fn user_message(&self) -> Option<Message> {
        if self
            .internal_chat_message_metadata_passthrough
            .as_ref()
            .is_some_and(CodexMessageMetadata::internal)
        {
            return None;
        }
        let mut parts = Vec::new();
        let mut attachments = Vec::new();
        let mut image = None;
        for content in &self.content {
            match content.kind.as_str() {
                "input_text" => {
                    if let Some(tag) = CodexImageTag::parse(&content.text) {
                        image = Some(tag);
                    } else if content.text.trim() != "</image>" && !content.text.trim().is_empty() {
                        parts.push(content.text.clone());
                    }
                }
                "input_image" => {
                    if let Some(tag) = image.take() {
                        attachments.push(tag.attachment());
                    }
                }
                _ => {}
            }
        }
        let text = parts.join("\n");
        if Self::internal_text(&text) || text.trim().is_empty() && attachments.is_empty() {
            return None;
        }
        Some(Message::user_with_attachments(text, attachments))
    }

    fn assistant_message(&self) -> Option<Message> {
        let parts = self
            .content
            .iter()
            .filter(|content| content.kind == "output_text" && !content.text.trim().is_empty())
            .map(|content| content.text.clone())
            .collect::<Vec<_>>();
        if parts.is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::Text(parts.join("\n"))],
        })
    }

    fn tool_use(&self, args: &str) -> Option<Message> {
        let call_id = self.call_identity()?;
        if self.name.trim().is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::ToolUse {
                call_id,
                name: self.name.clone(),
                args: args.to_string(),
                parent_call_id: None,

                kind: None,
            }],
        })
    }

    fn tool_result(&self) -> Option<Message> {
        let call_id = self.call_identity()?;
        Some(Message::ToolResult {
            call_id,
            content: JsonText::new(&self.output).text(),
            is_error: self.is_error || self.status == "failed",
        })
    }

    fn web_search(&self, fallback_id: String) -> Option<Message> {
        let call_id = self.call_identity().unwrap_or(fallback_id);
        let args = if self.action.is_null() {
            String::new()
        } else {
            serde_json::to_string(&self.action).ok()?
        };
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::ToolUse {
                call_id,
                name: "web_search".to_string(),
                args,
                parent_call_id: None,

                kind: None,
            }],
        })
    }

    fn reasoning_message(&self) -> Option<Message> {
        let text = self
            .summary
            .iter()
            .filter(|content| content.kind == "summary_text" && !content.text.trim().is_empty())
            .map(|content| content.text.clone())
            .collect::<Vec<_>>()
            .join("\n");
        if text.is_empty() {
            return None;
        }
        Some(Message::Assistant {
            blocks: vec![AssistantBlock::Thinking(text)],
        })
    }

    fn call_identity(&self) -> Option<String> {
        if !self.call_id.trim().is_empty() {
            return Some(self.call_id.clone());
        }
        if !self.id.trim().is_empty() {
            return Some(self.id.clone());
        }
        None
    }

    fn internal_text(text: &str) -> bool {
        let text = text.trim_start();
        text.starts_with("<codex_internal_context") || text.starts_with("<subagent_notification>")
    }
}

#[derive(Deserialize)]
struct CodexConversationContent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: String,
}

#[derive(Default, Deserialize)]
struct CodexMessageMetadata {
    #[serde(default)]
    content_item_kinds: Vec<String>,
}

impl CodexMessageMetadata {
    fn internal(&self) -> bool {
        !self.content_item_kinds.is_empty()
            && !self
                .content_item_kinds
                .iter()
                .any(|kind| kind.starts_with("user."))
    }
}

struct CodexImageTag(PathBuf);

impl CodexImageTag {
    fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if !text.starts_with("<image ") || !text.ends_with('>') {
            return None;
        }
        let (_, path) = text.split_once("path=\"")?;
        let (path, _) = path.split_once('"')?;
        if path.is_empty() {
            return None;
        }
        Some(Self(PathBuf::from(path)))
    }

    fn attachment(self) -> AgentAttachment {
        let name = self
            .0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("image")
            .to_string();
        let mime_type = match self
            .0
            .extension()
            .and_then(|extension| extension.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("tif" | "tiff") => "image/tiff",
            Some("heic") => "image/heic",
            _ => "application/octet-stream",
        }
        .to_string();
        let size = crate::driver::fs::ExternalFsIo::metadata(&self.0)
            .map(|metadata| metadata.len())
            .unwrap_or_default();
        AgentAttachment {
            path: self.0.to_string_lossy().into_owned(),
            name,
            mime_type,
            size,
        }
    }
}

#[cfg(test)]
mod tests;
