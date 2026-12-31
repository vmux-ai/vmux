use std::collections::HashSet;

use agent_client_protocol::schema::v1::{
    ContentBlock, SessionUpdate, ToolCallContent, ToolCallLocation, ToolKind,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentAttachment, FileTouchKind};
use vmux_api::session::{Message, ToolKind as SessionToolKind};
use vmux_ecs::Order;

pub(crate) use self::config::{ApprovalDetailsQuery, ApprovalDetailsRequest};
use crate::acp::transport::AcpProjectionSenders;

mod blocks;
mod config;
mod file_touch;
mod observers;
mod tool_call;

pub(super) struct AcpProjectionPlugin;

impl Plugin for AcpProjectionPlugin {
    fn build(&self, app: &mut App) {
        AcpProjectionSenders::add_channels(app);
        app.add_plugins(observers::ObserverPlugin);
    }
}

#[derive(Component, Default)]
pub(crate) struct AcpProjectionOrder(u32);

#[derive(Component)]
pub(crate) struct AcpTranscriptEntry;

#[derive(Component)]
pub(crate) struct AcpMessage(pub(super) Message);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct AcpToolCallId(String);

struct AcpToolInput<'a>(Option<&'a serde_json::Value>);

impl From<AcpToolInput<'_>> for String {
    fn from(raw: AcpToolInput<'_>) -> Self {
        raw.0
            .map(serde_json::Value::to_string)
            .unwrap_or_else(|| "{}".to_string())
    }
}

struct MappedToolKind(SessionToolKind);

impl From<ToolKind> for MappedToolKind {
    fn from(kind: ToolKind) -> Self {
        Self(match kind {
            ToolKind::Read => SessionToolKind::Read,
            ToolKind::Edit => SessionToolKind::Edit,
            ToolKind::Delete => SessionToolKind::Delete,
            ToolKind::Move => SessionToolKind::Move,
            ToolKind::Search => SessionToolKind::Search,
            ToolKind::Execute => SessionToolKind::Execute,
            ToolKind::Think => SessionToolKind::Think,
            ToolKind::Fetch => SessionToolKind::Fetch,
            ToolKind::SwitchMode => SessionToolKind::SwitchMode,
            _ => SessionToolKind::Other,
        })
    }
}

struct ParsedToolContent {
    diffs: Vec<(String, Option<String>, String)>,
    diff_locations: Vec<ToolCallLocation>,
    output: String,
    has_terminal: bool,
    has_text: bool,
}

impl From<&[ToolCallContent]> for ParsedToolContent {
    fn from(content: &[ToolCallContent]) -> Self {
        let mut diffs = Vec::new();
        let mut diff_locations = Vec::new();
        let mut seen_paths = HashSet::new();
        let mut output = String::new();
        let mut has_terminal = false;
        let mut has_text = false;
        for item in content {
            match item {
                ToolCallContent::Diff(diff) => {
                    if seen_paths.insert(diff.path.clone()) {
                        diff_locations.push(ToolCallLocation::new(diff.path.clone()));
                    }
                    let path = diff.path.to_string_lossy().into_owned();
                    diffs.push((path, diff.old_text.clone(), diff.new_text.clone()));
                }
                ToolCallContent::Terminal(_) => has_terminal = true,
                ToolCallContent::Content(inner) => {
                    if let ContentBlock::Text(text) = &inner.content {
                        if !text.text.is_empty() {
                            has_text = true;
                        }
                        if !output.is_empty() {
                            output.push('\n');
                        }
                        output.push_str(&text.text);
                    }
                }
                _ => {}
            }
        }
        Self {
            diffs,
            diff_locations,
            output,
            has_terminal,
            has_text,
        }
    }
}

#[derive(EntityEvent)]
struct BeginHistoryReplay {
    #[event_target]
    session: Entity,
}

#[derive(EntityEvent)]
struct ApplySessionUpdate {
    #[event_target]
    session: Entity,
    update: Box<SessionUpdate>,
}

#[derive(EntityEvent)]
struct FinishHistoryReplay {
    #[event_target]
    session: Entity,
    loaded: bool,
}

#[derive(EntityEvent)]
struct EmitTranscriptSnapshot {
    #[event_target]
    session: Entity,
}

#[derive(EntityEvent)]
struct EmitProposedDiff {
    #[event_target]
    session: Entity,
    call_id: String,
    path: String,
    old_text: Option<String>,
    new_text: String,
}

#[derive(EntityEvent)]
struct EmitFileTouched {
    #[event_target]
    session: Entity,
    path: String,
    line: Option<u32>,
    kind: FileTouchKind,
}

#[derive(EntityEvent)]
struct ResolveApprovalDetails {
    #[event_target]
    session: Entity,
    request: ApprovalDetailsRequest,
}

#[derive(EntityEvent)]
pub(super) struct RecordUserMessage {
    #[event_target]
    pub(super) session: Entity,
    pub(super) text: String,
    pub(super) attachments: Vec<AgentAttachment>,
}

pub(crate) struct AcpTranscripts<'a, 'w, 's, 'c, 'o, 'm>(
    pub(crate) &'a Query<'w, 's, (&'c ChildOf, &'o Order, &'m AcpMessage), With<AcpTranscriptEntry>>,
    pub(crate) Entity,
);

impl From<AcpTranscripts<'_, '_, '_, '_, '_, '_>> for Vec<Message> {
    fn from(AcpTranscripts(query, session): AcpTranscripts<'_, '_, '_, '_, '_, '_>) -> Self {
        let mut ordered = Self::new();
        let mut raw = Vec::new();
        for (parent, order, message) in query {
            if parent.parent() == session {
                raw.push((order.0, &message.0));
            }
        }
        raw.sort_by_key(|(order, _)| *order);
        ordered.reserve(raw.len());
        for (_, message) in raw {
            ordered.push(message.clone());
        }
        ordered
    }
}

#[cfg(test)]
mod tests;
