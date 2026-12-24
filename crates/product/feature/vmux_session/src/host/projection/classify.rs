use vmux_api::chat::{ChatActivityKind, ChatToolKind};
use vmux_ui::LanguageIconPath;

use super::kind::ToolDescriptor;
use super::paths::ToolArgumentPaths;

pub(super) struct ToolClassification<'a> {
    pub(super) kind: Option<vmux_api::session::ToolKind>,
    pub(super) name: &'a str,
    pub(super) args: &'a str,
}

impl ToolClassification<'_> {
    pub(super) fn tool_kind(&self) -> ChatToolKind {
        let descriptor = ToolDescriptor {
            name: self.name,
            args: self.args,
        };
        match self.kind {
            Some(vmux_api::session::ToolKind::Think) if descriptor.is_guardian() => {
                ChatToolKind::Guardian
            }
            Some(vmux_api::session::ToolKind::Read) => {
                if ToolArgumentPaths(self.args).reads_skill() {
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
            _ => descriptor.kind(),
        }
    }

    pub(super) fn activity(&self) -> ChatActivityKind {
        self.kind
            .and_then(|kind| self.classified_activity(kind))
            .unwrap_or_else(|| self.inferred_activity())
    }

    fn classified_activity(&self, kind: vmux_api::session::ToolKind) -> Option<ChatActivityKind> {
        let descriptor = ToolDescriptor {
            name: self.name,
            args: self.args,
        };
        Some(match kind {
            vmux_api::session::ToolKind::Read => ChatActivityKind::ReadFile,
            vmux_api::session::ToolKind::Edit
            | vmux_api::session::ToolKind::Delete
            | vmux_api::session::ToolKind::Move => ChatActivityKind::WriteFile,
            vmux_api::session::ToolKind::Search => ChatActivityKind::Search,
            vmux_api::session::ToolKind::Execute => ChatActivityKind::Command,
            vmux_api::session::ToolKind::Think if descriptor.is_guardian() => {
                ChatActivityKind::Guardian
            }
            vmux_api::session::ToolKind::Think => ChatActivityKind::Thinking,
            vmux_api::session::ToolKind::Fetch => ChatActivityKind::Browser,
            _ => return None,
        })
    }

    fn inferred_activity(&self) -> ChatActivityKind {
        if let Some(path) = ToolArgumentPaths(self.args)
            .file_path()
            .and_then(|path| LanguageIconPath::from_hint(&path))
        {
            return ChatActivityKind::Language(path);
        }
        if let Some(path) = LanguageIconPath::from_text(self.name)
            .or_else(|| LanguageIconPath::from_text(self.args))
        {
            return ChatActivityKind::Language(path);
        }
        match (ToolDescriptor {
            name: self.name,
            args: self.args,
        })
        .kind()
        {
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
