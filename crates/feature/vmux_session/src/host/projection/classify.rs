use vmux_api::chat::{ChatActivityKind, ChatToolKind};
use vmux_ui::LanguageIconPath;

use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn classified_kind(
        kind: Option<vmux_api::session::ToolKind>,
        name: &str,
        args: &str,
    ) -> ChatToolKind {
        match kind {
            Some(vmux_api::session::ToolKind::Think) if Self::is_guardian(name) => {
                ChatToolKind::Guardian
            }
            Some(vmux_api::session::ToolKind::Read) => {
                if Self::arguments_read_skill(args) {
                    ChatToolKind::ReadSkill
                } else {
                    ChatToolKind::ReadFile
                }
            }
            Some(
                vmux_api::session::ToolKind::Edit
                | vmux_api::session::ToolKind::Delete
                | vmux_api::session::ToolKind::Move,
            ) => ChatToolKind::WriteFile,
            Some(vmux_api::session::ToolKind::Search) => ChatToolKind::Search,
            Some(vmux_api::session::ToolKind::Execute) => ChatToolKind::Command,
            Some(vmux_api::session::ToolKind::Fetch) => ChatToolKind::Browser,
            Some(vmux_api::session::ToolKind::Think | vmux_api::session::ToolKind::SwitchMode) => {
                ChatToolKind::Other
            }
            _ => Self::tool_kind(name, args),
        }
    }

    pub(super) fn classified_activity(
        kind: vmux_api::session::ToolKind,
        name: &str,
    ) -> Option<ChatActivityKind> {
        Some(match kind {
            vmux_api::session::ToolKind::Read => ChatActivityKind::ReadFile,
            vmux_api::session::ToolKind::Edit
            | vmux_api::session::ToolKind::Delete
            | vmux_api::session::ToolKind::Move => ChatActivityKind::WriteFile,
            vmux_api::session::ToolKind::Search => ChatActivityKind::Search,
            vmux_api::session::ToolKind::Execute => ChatActivityKind::Command,
            vmux_api::session::ToolKind::Think if Self::is_guardian(name) => {
                ChatActivityKind::Guardian
            }
            vmux_api::session::ToolKind::Think => ChatActivityKind::Thinking,
            vmux_api::session::ToolKind::Fetch => ChatActivityKind::Browser,
            _ => return None,
        })
    }

    pub(super) fn activity_for_tool(name: &str, args: &str) -> ChatActivityKind {
        if let Some(path) = ChatTurnProjection::tool_file_path(args)
            .and_then(|path| LanguageIconPath::from_hint(&path))
        {
            return ChatActivityKind::Language(path);
        }
        if let Some(path) =
            LanguageIconPath::from_text(name).or_else(|| LanguageIconPath::from_text(args))
        {
            return ChatActivityKind::Language(path);
        }
        match ChatTurnProjection::tool_kind(name, args) {
            ChatToolKind::Guardian => ChatActivityKind::Guardian,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill => ChatActivityKind::ReadFile,
            ChatToolKind::WriteFile => ChatActivityKind::WriteFile,
            ChatToolKind::Layout => ChatActivityKind::Layout,
            ChatToolKind::Worktree => ChatActivityKind::Worktree,
            ChatToolKind::Image => ChatActivityKind::Image,
            ChatToolKind::Screenshot => ChatActivityKind::Screenshot,
            ChatToolKind::OpenPage => ChatActivityKind::OpenPage,
            ChatToolKind::Browser => ChatActivityKind::Browser,
            ChatToolKind::Search => ChatActivityKind::Search,
            ChatToolKind::Command => ChatActivityKind::Command,
            ChatToolKind::Other => ChatActivityKind::Tool,
        }
    }
}
