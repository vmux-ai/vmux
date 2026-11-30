use vmux_api::chat::{ChatBlock, ChatItem, ChatPlanStep, ChatSubagent, ChatTurn};
use vmux_api::prompt_media::ChatAttachment;
use vmux_api::protocol::{AgentAttachment, AgentPromptEnvelope};
use vmux_api::session::{AssistantBlock, Message, PlanStep, SubagentBlock};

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

    pub(super) fn tail(&self, limit: usize) -> ChatItemPage {
        let total = self.item_count();
        self.page(PageRange::new(total.saturating_sub(limit), total, total))
    }

    pub(super) fn tail_with_prompt(&self, limit: usize) -> ChatItemPage {
        let mut page = self.tail(limit);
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
        self.page(PageRange::new(end.saturating_sub(limit), end, total))
    }

    #[cfg(test)]
    fn all(&self) -> Vec<ChatItem> {
        self.page(PageRange::new(0, usize::MAX, self.item_count()))
            .items
    }

    #[cfg(test)]
    fn between(&self, start: usize, end: usize) -> ChatItemPage {
        self.page(PageRange::new(start, end, self.item_count()))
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

    fn page(&self, range: PageRange) -> ChatItemPage {
        let mut builder = PageBuilder::new(range.start, range.end, self.durations);

        for (index, message) in self.imported.iter().chain(self.live).enumerate() {
            let created_at_ms = index
                .checked_sub(self.imported.len())
                .and_then(|index| self.message_times.get(index))
                .copied()
                .unwrap_or_default();
            let event_id = index
                .checked_sub(self.imported.len())
                .and_then(|index| self.event_ids.get(index));
            builder.push(
                message,
                created_at_ms,
                event_id
                    .map(vmux_api::session::EventId::as_str)
                    .unwrap_or_default(),
            );
        }
        builder.flush_turn();
        if self.running
            && range.end == range.total
            && let Some(ChatItem::Turn(last)) = builder.items.last_mut()
        {
            last.running = true;
            last.duration_secs = None;
            super::projection::ChatTurnProjection::apply(last);
        }
        ChatItemPage {
            items: builder.items,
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

impl PageRange {
    fn new(start: usize, end: usize, total: usize) -> Self {
        let start = start.min(total);
        let end = end.min(total).max(start);
        Self { start, end, total }
    }
}

impl PageBuilder<'_> {
    fn push(&mut self, message: &Message, created_at_ms: u64, event_id: &str) {
        match message {
            Message::User { text, attachments } => {
                self.flush_turn();
                let (context, text) = AgentPromptEnvelope::new(text)
                    .split()
                    .map(|(context, display)| (Some(context), display))
                    .unwrap_or((None, text));
                if !text.trim().is_empty() || !attachments.is_empty() {
                    self.push_user(text, context, attachments, created_at_ms, event_id);
                }
                self.start_turn(created_at_ms);
            }
            Message::Assistant { blocks } => {
                self.start_agent_turn(created_at_ms);
                if let Some(turn) = self.current.as_mut() {
                    Self::push_assistant_blocks(turn, blocks, event_id);
                }
            }
            Message::ToolResult {
                call_id,
                content,
                is_error,
            } => {
                self.start_agent_turn(created_at_ms);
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

impl<'a> PageBuilder<'a> {
    fn new(start: usize, end: usize, durations: &'a [u32]) -> Self {
        Self {
            items: Vec::with_capacity(end.saturating_sub(start)),
            start,
            end,
            item_index: 0,
            turn_ordinal: 0,
            durations,
            current_exists: false,
            current_has_agent_event: false,
            current: None,
        }
    }

    fn captures(&self) -> bool {
        self.item_index >= self.start && self.item_index < self.end
    }

    fn start_turn(&mut self, created_at_ms: u64) {
        if self.current_exists {
            return;
        }
        self.current_exists = true;
        if self.captures() {
            self.current = Some(ChatTurn {
                created_at_ms,
                ..ChatTurn::default()
            });
        }
    }

    fn start_agent_turn(&mut self, created_at_ms: u64) {
        self.start_turn(created_at_ms);
        if self.current_has_agent_event {
            return;
        }
        self.current_has_agent_event = true;
        if let Some(turn) = self.current.as_mut() {
            turn.created_at_ms = created_at_ms;
        }
    }

    fn push_user(
        &mut self,
        text: &str,
        context: Option<&str>,
        attachments: &[AgentAttachment],
        created_at_ms: u64,
        event_id: &str,
    ) {
        if self.captures() {
            self.items.push(ChatItem::User {
                event_id: event_id.to_string(),
                text: text.to_string(),
                context: context.map(str::to_string),
                attachments: attachments
                    .iter()
                    .map(|attachment| ChatAttachment {
                        path: attachment.path.clone(),
                        name: attachment.name.clone(),
                        mime_type: attachment.mime_type.clone(),
                        size: attachment.size,
                        preview_data_url: String::new(),
                        media_url: String::new(),
                    })
                    .collect(),
                created_at_ms,
            });
        }
        self.item_index += 1;
    }

    fn flush_turn(&mut self) {
        if !self.current_exists {
            return;
        }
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
}

impl PageBuilder<'_> {
    fn push_assistant_blocks(turn: &mut ChatTurn, blocks: &[AssistantBlock], event_id: &str) {
        for (ordinal, block) in blocks.iter().enumerate() {
            let start = turn.blocks.len();
            match block {
                AssistantBlock::Text(text) => Self::push_assistant_text(turn, text),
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
                AssistantBlock::Subagent(subagent) => turn
                    .blocks
                    .push(ChatBlock::Subagent(Box::new(Self::map_subagent(subagent)))),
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
                    steps: steps.iter().map(Self::map_plan_step).collect(),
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

    fn push_assistant_text(turn: &mut ChatTurn, text: &str) {
        let mut prose = String::new();
        for line in text.split_inclusive('\n') {
            if let Some((attempt, total)) = Self::reconnect_progress(line.trim()) {
                Self::push_prose(turn, &mut prose);
                Self::push_reconnect(turn, attempt, total);
            } else {
                prose.push_str(line);
            }
        }
        Self::push_prose(turn, &mut prose);
    }

    fn push_prose(turn: &mut ChatTurn, prose: &mut String) {
        if prose.trim().is_empty() {
            prose.clear();
            return;
        }
        turn.blocks
            .push(ChatBlock::Text(std::mem::take(prose).trim().to_string()));
    }

    fn push_reconnect(turn: &mut ChatTurn, attempt: u32, total: u32) {
        let block = ChatBlock::Reconnect { attempt, total };
        if matches!(turn.blocks.last(), Some(ChatBlock::Reconnect { .. })) {
            *turn.blocks.last_mut().expect("reconnect tail") = block;
        } else {
            turn.blocks.push(block);
        }
    }

    fn reconnect_progress(text: &str) -> Option<(u32, u32)> {
        let rest = text.strip_prefix("Reconnecting")?;
        let rest = rest.trim_start_matches('.').trim_start_matches('…').trim();
        let (attempt, total) = rest.split_once('/')?;
        Some((attempt.trim().parse().ok()?, total.trim().parse().ok()?))
    }

    fn map_plan_step(step: &PlanStep) -> ChatPlanStep {
        ChatPlanStep {
            content: step.content.clone(),
            status: step.status.clone(),
        }
    }

    fn map_subagent(subagent: &SubagentBlock) -> ChatSubagent {
        ChatSubagent {
            call_id: subagent.call_id.clone(),
            provider: subagent.provider.clone(),
            title: subagent.title.clone(),
            status: subagent.status.clone(),
            activity: subagent.activity.clone(),
            agent_name: subagent.agent_name.clone(),
            thread_id: subagent.thread_id.clone(),
            parent_thread_id: subagent.parent_thread_id.clone(),
            child_thread_ids: subagent.child_thread_ids.clone(),
            parent_call_id: subagent.parent_call_id.clone(),
            prompt: subagent.prompt.clone(),
            model: subagent.model.clone(),
            reasoning_effort: subagent.reasoning_effort.clone(),
            raw_input: subagent.raw_input.clone(),
        }
    }
}

#[cfg(test)]
mod tests;
