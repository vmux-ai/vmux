use std::{iter, mem};

use vmux_api::chat::{ChatBlock, ChatItem, ChatTurn};
use vmux_api::prompt_media::ChatAttachment;
#[cfg(test)]
use vmux_api::protocol::AgentAttachment;
use vmux_api::protocol::AgentPromptEnvelope;
#[cfg(test)]
use vmux_api::session::SubagentBlock;
use vmux_api::session::{AssistantBlock, EventId, Message};

use super::TranscriptPage;

#[derive(Default)]
pub(super) struct ChatMessages<'a> {
    pub(super) imported: &'a [Message],
    pub(super) live: &'a [Message],
    pub(super) message_times: &'a [u64],
    pub(super) durations: &'a [u32],
    pub(super) running: bool,
    pub(super) event_ids: &'a [EventId],
}

pub(super) struct TailWithPrompt<'a> {
    pub(super) messages: &'a ChatMessages<'a>,
    pub(super) limit: usize,
}

pub(super) struct ChatPageTail<'a> {
    pub(super) messages: &'a ChatMessages<'a>,
    pub(super) limit: usize,
}

pub(super) struct ChatPageBefore<'a> {
    pub(super) messages: &'a ChatMessages<'a>,
    pub(super) before: usize,
    pub(super) limit: usize,
}

struct ChatPageSlice<'a> {
    messages: &'a ChatMessages<'a>,
    start: usize,
    end: usize,
    total: usize,
}

impl From<&ChatMessages<'_>> for usize {
    fn from(messages: &ChatMessages<'_>) -> Self {
        let mut count = 0usize;
        let mut current_turn = false;
        for message in messages.imported.iter().chain(messages.live) {
            match message {
                Message::User { text, attachments } => {
                    if current_turn {
                        count += 1;
                    }
                    let text = AgentPromptEnvelope::new(text).display().unwrap_or(text);
                    if !text.trim().is_empty() || !attachments.is_empty() {
                        count += 1;
                    }
                    current_turn = true;
                }
                Message::Assistant { .. } | Message::ToolResult { .. } => current_turn = true,
            }
        }
        if current_turn {
            count += 1;
        }
        count
    }
}

impl From<TailWithPrompt<'_>> for TranscriptPage {
    fn from(input: TailWithPrompt<'_>) -> Self {
        let mut page = Self::from(ChatPageTail {
            messages: input.messages,
            limit: input.limit,
        });
        if page.start == 0 || !matches!(page.items.first(), Some(ChatItem::Turn(_))) {
            return page;
        }
        let previous = Self::from(ChatPageBefore {
            messages: input.messages,
            before: page.start as usize,
            limit: 1,
        });
        if matches!(previous.items.first(), Some(ChatItem::User { .. })) {
            page.start = previous.start;
            page.items.splice(0..0, previous.items);
        }
        page
    }
}

impl From<ChatPageBefore<'_>> for TranscriptPage {
    fn from(input: ChatPageBefore<'_>) -> Self {
        let total = usize::from(input.messages);
        let end = input.before.min(total);
        Self::from(ChatPageSlice {
            messages: input.messages,
            start: end.saturating_sub(input.limit),
            end,
            total,
        })
    }
}

#[cfg(test)]
impl<'a> ChatMessages<'a> {
    pub(super) fn new(
        imported: &'a [Message],
        live: &'a [Message],
        message_times: &'a [u64],
        durations: &'a [u32],
        running: bool,
    ) -> Self {
        Self {
            imported,
            live,
            message_times,
            durations,
            running,
            event_ids: &[],
        }
    }

    pub(super) fn with_event_ids(mut self, event_ids: &'a [EventId]) -> Self {
        self.event_ids = event_ids;
        self
    }

    pub(super) fn tail_with_prompt(&self, limit: usize) -> TranscriptPage {
        TranscriptPage::from(TailWithPrompt {
            messages: self,
            limit,
        })
    }

    pub(super) fn before(&self, before: usize, limit: usize) -> TranscriptPage {
        TranscriptPage::from(ChatPageBefore {
            messages: self,
            before,
            limit,
        })
    }

    fn all(&self) -> Vec<ChatItem> {
        let total = usize::from(self);
        TranscriptPage::from(ChatPageSlice {
            messages: self,
            start: 0,
            end: total,
            total,
        })
        .items
    }

    fn between(&self, start: usize, end: usize) -> TranscriptPage {
        let total = usize::from(self);
        TranscriptPage::from(ChatPageSlice {
            messages: self,
            start,
            end,
            total,
        })
    }

    fn assistant(blocks: Vec<AssistantBlock>) -> Message {
        Message::Assistant { blocks }
    }

    fn tool(id: &str) -> AssistantBlock {
        AssistantBlock::ToolUse {
            call_id: id.into(),
            name: "run".into(),
            args: "{}".into(),
            parent_call_id: None,
            kind: None,
        }
    }

    fn subagent(id: &str) -> AssistantBlock {
        AssistantBlock::Subagent(Box::new(SubagentBlock {
            call_id: id.into(),
            provider: "Claude".into(),
            title: "Inspect ACP support".into(),
            status: "in_progress".into(),
            activity: "delegate".into(),
            agent_name: Some("Explore".into()),
            thread_id: None,
            parent_thread_id: None,
            child_thread_ids: Vec::new(),
            parent_call_id: None,
            prompt: Some("Trace metadata".into()),
            model: Some("sonnet".into()),
            reasoning_effort: None,
            raw_input: "{}".into(),
        }))
    }
}

impl From<ChatPageTail<'_>> for TranscriptPage {
    fn from(input: ChatPageTail<'_>) -> Self {
        let total = usize::from(input.messages);
        Self::from(ChatPageSlice {
            messages: input.messages,
            start: total.saturating_sub(input.limit),
            end: total,
            total,
        })
    }
}

impl From<ChatPageSlice<'_>> for TranscriptPage {
    fn from(slice: ChatPageSlice<'_>) -> Self {
        let messages = slice.messages;
        let total = slice.total;
        let start = slice.start.min(total);
        let end = slice.end.min(total).max(start);
        let mut builder = PageBuilder {
            items: Vec::with_capacity(end.saturating_sub(start)),
            start,
            end,
            item_index: 0,
            turn_ordinal: 0,
            durations: messages.durations,
            current_exists: false,
            current_has_agent_event: false,
            current: None,
        };
        builder.extend(
            messages
                .imported
                .iter()
                .chain(messages.live)
                .enumerate()
                .map(|(index, message)| {
                    let created_at_ms = index
                        .checked_sub(messages.imported.len())
                        .and_then(|index| messages.message_times.get(index))
                        .copied()
                        .unwrap_or_default();
                    let event_id = index
                        .checked_sub(messages.imported.len())
                        .and_then(|index| messages.event_ids.get(index))
                        .map(EventId::as_str)
                        .unwrap_or_default();
                    (message, created_at_ms, event_id)
                }),
        );
        let mut items = Vec::from(builder);
        if messages.running
            && end == total
            && let Some(ChatItem::Turn(last)) = items.last_mut()
        {
            last.running = true;
            last.duration_secs = None;
            let () = super::projection::ChatTurnProjection(last).into();
        }
        Self {
            items,
            start: u32::try_from(start).unwrap_or(u32::MAX),
            end: u32::try_from(end).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        }
    }
}

struct PageBuilder<'a> {
    items: Vec<ChatItem>,
    start: usize,
    end: usize,
    item_index: usize,
    turn_ordinal: usize,
    durations: &'a [u32],
    current_exists: bool,
    current_has_agent_event: bool,
    current: Option<ChatTurn>,
}

impl From<PageBuilder<'_>> for Vec<ChatItem> {
    fn from(mut builder: PageBuilder<'_>) -> Self {
        if builder.current_exists
            && let Some(mut turn) = builder.current.take()
        {
            turn.duration_secs = builder.durations.get(builder.turn_ordinal).copied();
            let () = super::projection::ChatTurnProjection(&mut turn).into();
            builder.items.push(ChatItem::Turn(turn));
        }
        builder.items
    }
}

impl<'b> Extend<(&'b Message, u64, &'b str)> for PageBuilder<'_> {
    fn extend<T: IntoIterator<Item = (&'b Message, u64, &'b str)>>(&mut self, iter: T) {
        for (message, created_at_ms, event_id) in iter {
            match message {
                Message::User { text, attachments } => {
                    if self.current_exists {
                        if let Some(mut turn) = self.current.take() {
                            turn.duration_secs = self.durations.get(self.turn_ordinal).copied();
                            let () = super::projection::ChatTurnProjection(&mut turn).into();
                            self.items.push(ChatItem::Turn(turn));
                        }
                        self.current_exists = false;
                        self.current_has_agent_event = false;
                        self.turn_ordinal += 1;
                        self.item_index += 1;
                    }
                    let (context, text) = AgentPromptEnvelope::new(text)
                        .split()
                        .map(|(context, display)| (Some(context), display))
                        .unwrap_or((None, text));
                    if !text.trim().is_empty() || !attachments.is_empty() {
                        if self.item_index >= self.start && self.item_index < self.end {
                            self.items.push(ChatItem::User {
                                event_id: event_id.to_string(),
                                text: text.to_string(),
                                context: context.map(str::to_string),
                                attachments: attachments.iter().map(ChatAttachment::from).collect(),
                                created_at_ms,
                            });
                        }
                        self.item_index += 1;
                    }
                    if !self.current_exists {
                        self.current_exists = true;
                        if self.item_index >= self.start && self.item_index < self.end {
                            self.current = Some(ChatTurn {
                                created_at_ms,
                                ..ChatTurn::default()
                            });
                        }
                    }
                }
                Message::Assistant { blocks } => {
                    if !self.current_exists {
                        self.current_exists = true;
                        if self.item_index >= self.start && self.item_index < self.end {
                            self.current = Some(ChatTurn {
                                created_at_ms,
                                ..ChatTurn::default()
                            });
                        }
                    }
                    if !self.current_has_agent_event {
                        self.current_has_agent_event = true;
                        if let Some(turn) = self.current.as_mut() {
                            turn.created_at_ms = created_at_ms;
                        }
                    }
                    if self.current.is_some() {
                        self.extend(iter::once((blocks.as_slice(), event_id)));
                    }
                }
                Message::ToolResult {
                    call_id,
                    content,
                    is_error,
                } => {
                    if !self.current_exists {
                        self.current_exists = true;
                        if self.item_index >= self.start && self.item_index < self.end {
                            self.current = Some(ChatTurn {
                                created_at_ms,
                                ..ChatTurn::default()
                            });
                        }
                    }
                    if !self.current_has_agent_event {
                        self.current_has_agent_event = true;
                        if let Some(turn) = self.current.as_mut() {
                            turn.created_at_ms = created_at_ms;
                        }
                    }
                    if let Some(turn) = self.current.as_mut() {
                        turn.blocks.push(ChatBlock::ToolResult {
                            call_id: call_id.clone(),
                            content: content.clone(),
                            is_error: *is_error,
                        });
                        turn.block_ids.push(event_id.to_string());
                    }
                }
            }
        }
    }
}

impl<'b> Extend<(&'b [AssistantBlock], &'b str)> for PageBuilder<'_> {
    fn extend<T: IntoIterator<Item = (&'b [AssistantBlock], &'b str)>>(&mut self, iter: T) {
        let Some(turn) = self.current.as_mut() else {
            return;
        };
        for (blocks, event_id) in iter {
            for (ordinal, block) in blocks.iter().enumerate() {
                let start = turn.blocks.len();
                match block {
                    AssistantBlock::Text(text) => {
                        let mut prose = String::new();
                        for line in text.split_inclusive('\n') {
                            let reconnect = line
                                .trim()
                                .strip_prefix("Reconnecting")
                                .map(|rest| {
                                    rest.trim_start_matches('.').trim_start_matches('…').trim()
                                })
                                .and_then(|rest| rest.split_once('/'))
                                .and_then(|(attempt, total)| {
                                    Some((
                                        attempt.trim().parse::<u32>().ok()?,
                                        total.trim().parse::<u32>().ok()?,
                                    ))
                                });
                            if let Some((attempt, total)) = reconnect {
                                if !prose.trim().is_empty() {
                                    turn.blocks.push(ChatBlock::Text(
                                        mem::take(&mut prose).trim().to_string(),
                                    ));
                                } else {
                                    prose.clear();
                                }
                                if let Some(last @ ChatBlock::Reconnect { .. }) =
                                    turn.blocks.last_mut()
                                {
                                    *last = ChatBlock::Reconnect { attempt, total };
                                } else {
                                    turn.blocks.push(ChatBlock::Reconnect { attempt, total });
                                }
                            } else {
                                prose.push_str(line);
                            }
                        }
                        if !prose.trim().is_empty() {
                            turn.blocks.push(ChatBlock::Text(prose.trim().to_string()));
                        }
                    }
                    AssistantBlock::Thinking(text) => {
                        turn.blocks.push(ChatBlock::Thinking(text.clone()))
                    }
                    AssistantBlock::ToolUse {
                        call_id,
                        name,
                        args,
                        parent_call_id,
                        kind,
                    } => turn.blocks.push(ChatBlock::ToolUse {
                        call_id: call_id.clone(),
                        name: name.clone(),
                        args: args.clone(),
                        parent_call_id: parent_call_id.clone(),
                        kind: *kind,
                    }),
                    AssistantBlock::Subagent(subagent) => {
                        turn.blocks.push(ChatBlock::Subagent(subagent.clone()))
                    }
                    AssistantBlock::Diff {
                        call_id,
                        path,
                        old_text,
                        new_text,
                    } => turn.blocks.push(ChatBlock::Diff {
                        call_id: call_id.clone(),
                        path: path.clone(),
                        old_text: old_text.clone(),
                        new_text: new_text.clone(),
                    }),
                    AssistantBlock::Plan { steps } => turn.blocks.push(ChatBlock::Plan {
                        steps: steps.clone(),
                    }),
                }
                for part in 0..turn.blocks.len().saturating_sub(start) {
                    let id = if event_id.is_empty() {
                        String::new()
                    } else {
                        format!("{event_id}:{ordinal}:{part}")
                    };
                    turn.block_ids.push(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
