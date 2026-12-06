use vmux_api::chat::{
    ChatDiff, ChatDiffLine, ChatDiffLineKind, ChatPlanStatus, ChatSubagent, ChatSubagentState,
    ChatSubagentStatus, ChatSubagentSummary, ChatTurn,
};

use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn project_subagent(
        turn: &ChatTurn,
        index: u32,
        subagent: &ChatSubagent,
        children: &[usize],
    ) -> ChatSubagentState {
        ChatSubagentState {
            index,
            call_id: subagent.call_id.clone(),
            provider: subagent.provider.clone(),
            title: subagent.title.replace('_', " "),
            status: ChatTurnProjection::subagent_status(&subagent.status),
            activity: subagent.activity.replace('_', " "),
            agent_name: subagent.agent_name.clone(),
            thread_id: subagent.thread_id.clone(),
            parent_thread_id: subagent.parent_thread_id.clone(),
            child_threads: subagent.child_thread_ids.join(", "),
            prompt: subagent.prompt.clone(),
            model: subagent.model.clone(),
            reasoning_effort: subagent.reasoning_effort.clone(),
            raw_input: subagent.raw_input.clone(),
            children: ChatTurnProjection::tool_children(turn, children),
        }
    }

    pub(super) fn project_subagent_summary(
        index: usize,
        subagent: &ChatSubagent,
    ) -> ChatSubagentSummary {
        ChatSubagentSummary {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            title: subagent.title.replace('_', " "),
            status: ChatTurnProjection::subagent_status(&subagent.status),
            provider: subagent.provider.clone(),
            agent_name: subagent.agent_name.clone(),
            prompt: subagent.prompt.clone(),
        }
    }

    pub(super) fn project_diff(index: u32, path: &str, old_text: &str, new_text: &str) -> ChatDiff {
        let mut lines = Vec::new();
        for change in similar::TextDiff::from_lines(old_text, new_text).iter_all_changes() {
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
        ChatDiff {
            index,
            path: path.to_string(),
            name: path.rsplit('/').next().unwrap_or(path).to_string(),
            lines,
        }
    }

    fn subagent_status(status: &str) -> ChatSubagentStatus {
        match status {
            "in_progress" => ChatSubagentStatus::Running,
            "completed" => ChatSubagentStatus::Complete,
            "failed" => ChatSubagentStatus::Failed,
            _ => ChatSubagentStatus::Pending,
        }
    }

    pub(super) fn plan_status(status: &str) -> ChatPlanStatus {
        match status {
            "completed" => ChatPlanStatus::Complete,
            "in_progress" => ChatPlanStatus::Active,
            _ => ChatPlanStatus::Pending,
        }
    }

    pub(super) fn fallback_tool_label(name: &str) -> String {
        name.rsplit(['.', ':'])
            .next()
            .unwrap_or(name)
            .replace('_', " ")
    }
}
