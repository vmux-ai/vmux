use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Deserialize;
use vmux_api::media::MediaKind;
use vmux_api::session::{AgentAttachment, AssistantBlock, Message};
use vmux_contract::session::SourceUpdatedAt;

pub(super) use self::archive::{ArchiveFailure, CodexArchiveWriteJob};
pub(super) use self::reader::Reader;
pub(super) use self::rollout::RolloutLocator;
use super::conversation::JsonText;

mod archive;
mod reader;
mod rollout;

pub(crate) struct RolloutActivity {
    pub(crate) sid: String,
    pub(crate) updated_at: SourceUpdatedAt,
}

impl TryFrom<&Path> for RolloutActivity {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let metadata = path.symlink_metadata().map_err(|_| ())?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(());
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).ok_or(())?;
        let start = stem.len().checked_sub(36).ok_or(())?;
        let sid = stem.get(start..).ok_or(())?.to_string();
        let updated_at = metadata
            .modified()
            .map_err(|_| ())?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| ())?
            .as_millis()
            .min(i64::MAX as u128) as i64;
        Ok(Self {
            sid,
            updated_at: SourceUpdatedAt(updated_at),
        })
    }
}

#[derive(Deserialize)]
struct CodexConversationLine {
    #[serde(rename = "type")]
    kind: String,
    payload: CodexConversationPayload,
    #[serde(skip)]
    fallback_id: String,
}

pub(crate) struct CodexLine<'a>(pub(crate) &'a str);

impl From<CodexLine<'_>> for Vec<Message> {
    fn from(line: CodexLine<'_>) -> Self {
        let Ok(mut decoded) = serde_json::from_str::<CodexConversationLine>(line.0) else {
            return Vec::new();
        };
        decoded.fallback_id = String::from(ConversationIdentity(line.0));
        Option::<Message>::from(decoded).into_iter().collect()
    }
}

struct ConversationIdentity<'a>(&'a str);

impl From<ConversationIdentity<'_>> for String {
    fn from(line: ConversationIdentity<'_>) -> Self {
        let mut hasher = DefaultHasher::new();
        line.0.hash(&mut hasher);
        format!("codex-history-{:016x}", hasher.finish())
    }
}

impl From<CodexConversationLine> for Option<Message> {
    fn from(line: CodexConversationLine) -> Self {
        if line.kind != "response_item" {
            return None;
        }
        let fallback_id = line.fallback_id;
        let payload = line.payload;
        let call_id = if !payload.call_id.trim().is_empty() {
            Some(payload.call_id.clone())
        } else if !payload.id.trim().is_empty() {
            Some(payload.id.clone())
        } else {
            None
        };
        match payload.kind.as_str() {
            "message" => Option::from(&payload),
            "custom_tool_call" | "function_call" => {
                let call_id = call_id?;
                if payload.name.trim().is_empty() {
                    return None;
                }
                let args = if payload.kind == "custom_tool_call" {
                    payload.input
                } else {
                    payload.arguments
                };
                Some(Message::Assistant {
                    blocks: vec![AssistantBlock::ToolUse {
                        call_id,
                        name: payload.name,
                        args,
                        parent_call_id: None,
                        kind: None,
                    }],
                })
            }
            "custom_tool_call_output" | "function_call_output" => Some(Message::ToolResult {
                call_id: call_id?,
                content: String::from(JsonText(&payload.output)),
                is_error: payload.is_error || payload.status == "failed",
            }),
            "web_search_call" => {
                let args = if payload.action.is_null() {
                    String::new()
                } else {
                    serde_json::to_string(&payload.action).ok()?
                };
                Some(Message::Assistant {
                    blocks: vec![AssistantBlock::ToolUse {
                        call_id: call_id.unwrap_or(fallback_id),
                        name: "web_search".to_string(),
                        args,
                        parent_call_id: None,
                        kind: None,
                    }],
                })
            }
            "reasoning" => {
                let mut parts = Vec::new();
                for content in &payload.summary {
                    if content.kind == "summary_text" && !content.text.trim().is_empty() {
                        parts.push(content.text.clone());
                    }
                }
                let text = parts.join("\n");
                if text.is_empty() {
                    return None;
                }
                Some(Message::Assistant {
                    blocks: vec![AssistantBlock::Thinking(text)],
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
impl CodexConversationLine {
    fn message(mut self, fallback_id: String) -> Option<Message> {
        self.fallback_id = fallback_id;
        Option::from(self)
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

impl From<&CodexConversationPayload> for Option<Message> {
    fn from(payload: &CodexConversationPayload) -> Self {
        match payload.role.as_str() {
            "user" => {
                if payload
                    .internal_chat_message_metadata_passthrough
                    .as_ref()
                    .is_some_and(|meta| {
                        !meta.content_item_kinds.is_empty()
                            && !meta
                                .content_item_kinds
                                .iter()
                                .any(|kind| kind.starts_with("user."))
                    })
                {
                    return None;
                }
                let mut parts = Vec::new();
                let mut attachments = Vec::new();
                let mut image = None;
                for content in &payload.content {
                    match content.kind.as_str() {
                        "input_text" => {
                            if let Ok(tag) = CodexImageTag::try_from(content.text.as_str()) {
                                image = Some(tag);
                            } else if content.text.trim() != "</image>"
                                && !content.text.trim().is_empty()
                            {
                                parts.push(content.text.clone());
                            }
                        }
                        "input_image" => {
                            if let Some(tag) = image.take() {
                                attachments.push(AgentAttachment::from(tag));
                            }
                        }
                        _ => {}
                    }
                }
                let text = parts.join("\n");
                let trimmed = text.trim_start();
                if trimmed.starts_with("<codex_internal_context")
                    || trimmed.starts_with("<subagent_notification>")
                    || (text.trim().is_empty() && attachments.is_empty())
                {
                    return None;
                }
                Some(Message::user_with_attachments(text, attachments))
            }
            "assistant" => {
                let mut parts = Vec::new();
                for content in &payload.content {
                    if content.kind == "output_text" && !content.text.trim().is_empty() {
                        parts.push(content.text.clone());
                    }
                }
                if parts.is_empty() {
                    return None;
                }
                Some(Message::Assistant {
                    blocks: vec![AssistantBlock::Text(parts.join("\n"))],
                })
            }
            _ => None,
        }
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

struct CodexImageTag(PathBuf);

impl TryFrom<&str> for CodexImageTag {
    type Error = ();

    fn try_from(text: &str) -> Result<Self, Self::Error> {
        let text = text.trim();
        if !text.starts_with("<image ") || !text.ends_with('>') {
            return Err(());
        }
        let (_, path) = text.split_once("path=\"").ok_or(())?;
        let (path, _) = path.split_once('"').ok_or(())?;
        if path.is_empty() {
            return Err(());
        }
        Ok(Self(PathBuf::from(path)))
    }
}

impl From<CodexImageTag> for AgentAttachment {
    fn from(tag: CodexImageTag) -> Self {
        let name = tag
            .0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("image")
            .to_string();
        let mime_type = MediaKind::attachment_mime(&tag.0.to_string_lossy()).to_string();
        let size = tag
            .0
            .metadata()
            .map(|metadata| metadata.len())
            .unwrap_or_default();
        AgentAttachment {
            path: tag.0.to_string_lossy().into_owned(),
            name,
            mime_type,
            size,
        }
    }
}

#[cfg(test)]
mod tests;
