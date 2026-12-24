use vmux_api::chat::{
    ChatDiff, ChatDiffLine, ChatDiffLineKind, ChatPlanStatus, ChatSubagent, ChatSubagentState,
    ChatSubagentStatus, ChatSubagentSummary, ChatTurn,
};

use super::tool::ToolChildrenProjection;

pub(super) struct SubagentProjection<'a> {
    pub(super) turn: &'a ChatTurn,
    pub(super) index: u32,
    pub(super) subagent: &'a ChatSubagent,
    pub(super) children: &'a [usize],
}

impl From<SubagentProjection<'_>> for ChatSubagentState {
    fn from(input: SubagentProjection<'_>) -> Self {
        Self {
            index: input.index,
            call_id: input.subagent.call_id.clone(),
            provider: input.subagent.provider.clone(),
            title: input.subagent.title.replace('_', " "),
            status: ChatSubagentStatus::from(StatusText(&input.subagent.status)),
            activity: input.subagent.activity.replace('_', " "),
            agent_name: input.subagent.agent_name.clone(),
            thread_id: input.subagent.thread_id.clone(),
            parent_thread_id: input.subagent.parent_thread_id.clone(),
            child_threads: input.subagent.child_thread_ids.join(", "),
            prompt: input.subagent.prompt.clone(),
            model: input.subagent.model.clone(),
            reasoning_effort: input.subagent.reasoning_effort.clone(),
            raw_input: input.subagent.raw_input.clone(),
            children: Vec::from(ToolChildrenProjection {
                turn: input.turn,
                indices: input.children,
            }),
        }
    }
}

pub(super) struct SubagentSummaryProjection<'a> {
    pub(super) index: usize,
    pub(super) subagent: &'a ChatSubagent,
}

impl From<SubagentSummaryProjection<'_>> for ChatSubagentSummary {
    fn from(input: SubagentSummaryProjection<'_>) -> Self {
        Self {
            index: u32::try_from(input.index).unwrap_or(u32::MAX),
            title: input.subagent.title.replace('_', " "),
            status: ChatSubagentStatus::from(StatusText(&input.subagent.status)),
            provider: input.subagent.provider.clone(),
            agent_name: input.subagent.agent_name.clone(),
            prompt: input.subagent.prompt.clone(),
        }
    }
}

pub(super) struct DiffProjection<'a> {
    pub(super) index: u32,
    pub(super) path: &'a str,
    pub(super) old_text: &'a str,
    pub(super) new_text: &'a str,
}

impl From<DiffProjection<'_>> for ChatDiff {
    fn from(input: DiffProjection<'_>) -> Self {
        let mut lines = Vec::new();
        for change in
            similar::TextDiff::from_lines(input.old_text, input.new_text).iter_all_changes()
        {
            let kind = match change.tag() {
                similar::ChangeTag::Delete => ChatDiffLineKind::Removed,
                similar::ChangeTag::Insert => ChatDiffLineKind::Added,
                similar::ChangeTag::Equal => continue,
            };
            lines.push(ChatDiffLine {
                kind,
                text: change.value().trim_end_matches('\n').to_string(),
            });
        }
        Self {
            index: input.index,
            path: input.path.to_string(),
            name: input
                .path
                .rsplit('/')
                .next()
                .unwrap_or(input.path)
                .to_string(),
            lines,
        }
    }
}

pub(super) struct StatusText<'a>(pub(super) &'a str);

impl From<StatusText<'_>> for ChatSubagentStatus {
    fn from(status: StatusText<'_>) -> Self {
        match status.0 {
            "in_progress" => ChatSubagentStatus::Running,
            "completed" => ChatSubagentStatus::Complete,
            "failed" => ChatSubagentStatus::Failed,
            _ => ChatSubagentStatus::Pending,
        }
    }
}

impl From<StatusText<'_>> for ChatPlanStatus {
    fn from(status: StatusText<'_>) -> Self {
        match status.0 {
            "completed" => ChatPlanStatus::Complete,
            "in_progress" => ChatPlanStatus::Active,
            _ => ChatPlanStatus::Pending,
        }
    }
}

pub(super) struct FallbackToolLabel<'a>(pub(super) &'a str);

impl From<FallbackToolLabel<'_>> for String {
    fn from(name: FallbackToolLabel<'_>) -> Self {
        name.0
            .rsplit(['.', ':'])
            .next()
            .unwrap_or(name.0)
            .replace('_', " ")
    }
}
