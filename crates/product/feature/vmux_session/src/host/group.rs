use std::iter;

use vmux_api::chat::{ChatBlock, ChatItem, ChatTurn};
use vmux_api::prompt_media::ChatAttachment;
#[cfg(test)]
use vmux_api::protocol::AgentAttachment;
use vmux_api::protocol::AgentPromptEnvelope;
#[cfg(test)]
use vmux_api::session::SubagentBlock;
use vmux_api::session::{AssistantBlock, Message};

pub(super) struct ChatItemPage {
    pub items: Vec<ChatItem>,
    pub start: usize,
    pub end: usize,
    pub total: usize,
}

pub(super) struct ChatMessages<'a> {
    imported: &'a [Message],
    live: &'a [Message],
    message_times: &'a [u64],
    durations: &'a [u32],
    running: bool,
    event_ids: &'a [vmux_api::session::EventId],
}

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

    pub(super) fn with_event_ids(mut self, event_ids: &'a [vmux_api::session::EventId]) -> Self {
        self.event_ids = event_ids;
        self
    }

    pub(super) fn item_count(&self) -> usize {
        let mut count = 0usize;
        let mut current_turn = false;
        for message in self.imported.iter().chain(self.live) {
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

    pub(super) fn tail_with_prompt(&self, limit: usize) -> ChatItemPage {
        let mut page = ChatItemPage::from((self, limit));
        if page.start == 0 || !matches!(page.items.first(), Some(ChatItem::Turn(_))) {
            return page;
        }
        let previous = self.before(page.start, 1);
        if matches!(previous.items.first(), Some(ChatItem::User { .. })) {
            page.start = previous.start;
            page.items.splice(0..0, previous.items);
        }
        page
    }

    pub(super) fn before(&self, before: usize, limit: usize) -> ChatItemPage {
        let total = self.item_count();
        let end = before.min(total);
        ChatItemPage::from((
            self,
            PageRange::from((end.saturating_sub(limit), end, total)),
        ))
    }

    #[cfg(test)]
    fn all(&self) -> Vec<ChatItem> {
        ChatItemPage::from((self, PageRange::from((0, usize::MAX, self.item_count())))).items
    }

    #[cfg(test)]
    fn between(&self, start: usize, end: usize) -> ChatItemPage {
        ChatItemPage::from((self, PageRange::from((start, end, self.item_count()))))
    }

    #[cfg(test)]
    fn assistant(blocks: Vec<AssistantBlock>) -> Message {
        Message::Assistant { blocks }
    }

    #[cfg(test)]
    fn tool(id: &str) -> AssistantBlock {
        AssistantBlock::ToolUse {
            call_id: id.into(),
            name: "run".into(),
            args: "{}".into(),
            parent_call_id: None,
            kind: None,
        }
    }

    #[cfg(test)]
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

impl From<(&ChatMessages<'_>, usize)> for ChatItemPage {
    fn from((messages, limit): (&ChatMessages<'_>, usize)) -> Self {
        let total = messages.item_count();
        Self::from((
            messages,
            PageRange::from((total.saturating_sub(limit), total, total)),
        ))
    }
}

impl From<(&ChatMessages<'_>, PageRange)> for ChatItemPage {
    fn from((messages, range): (&ChatMessages<'_>, PageRange)) -> Self {
        let mut builder = PageBuilder {
            items: Vec::with_capacity(range.end.saturating_sub(range.start)),
            start: range.start,
            end: range.end,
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
                        .map(vmux_api::session::EventId::as_str)
                        .unwrap_or_default();
                    (message, created_at_ms, event_id)
                }),
        );
        let mut items = Vec::from(builder);
        if messages.running
            && range.end == range.total
            && let Some(ChatItem::Turn(last)) = items.last_mut()
        {
            last.running = true;
            last.duration_secs = None;
            super::projection::ChatTurnProjection::apply(last);
        }
        ChatItemPage {
            items,
            start: range.start,
            end: range.end,
            total: range.total,
        }
    }
}

struct PageRange {
    start: usize,
    end: usize,
    total: usize,
}

impl From<(usize, usize, usize)> for PageRange {
    fn from((start, end, total): (usize, usize, usize)) -> Self {
        let start = start.min(total);
        let end = end.min(total).max(start);
        Self { start, end, total }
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
            super::projection::ChatTurnProjection::apply(&mut turn);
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
                            super::projection::ChatTurnProjection::apply(&mut turn);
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
                                        std::mem::take(&mut prose).trim().to_string(),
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
