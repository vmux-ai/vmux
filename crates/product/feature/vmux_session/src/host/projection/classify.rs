use vmux_api::chat::{ChatActivityKind, ChatToolKind};
use vmux_api::session::ToolKind;
use vmux_ui::LanguageIconPath;

use super::kind::ToolDescriptor;
use super::paths::ToolArgumentPaths;

pub(super) struct ToolClassification<'a> {
    pub(super) kind: Option<ToolKind>,
    pub(super) name: &'a str,
    pub(super) args: &'a str,
}

impl ToolClassification<'_> {
    pub(super) fn tool_kind(&self) -> ChatToolKind {
        match self.kind {
            Some(ToolKind::Think)
                if ChatToolKind::from(ToolDescriptor {
                    name: self.name,
                    args: "",
                }) == ChatToolKind::Guardian =>
            {
                ChatToolKind::Guardian
            }
            Some(ToolKind::Read) => {
                if ToolArgumentPaths(self.args).reads_skill() {
                    ChatToolKind::ReadSkill
                } else {
                    ChatToolKind::ReadFile
                }
            }
            Some(ToolKind::Edit | ToolKind::Delete | ToolKind::Move) => ChatToolKind::WriteFile,
            Some(ToolKind::Search) => ChatToolKind::Search,
            Some(ToolKind::Execute) => ChatToolKind::Command,
            Some(ToolKind::Fetch) => ChatToolKind::Browser,
            Some(ToolKind::Think | ToolKind::SwitchMode) => ChatToolKind::Other,
            _ => ChatToolKind::from(ToolDescriptor {
                name: self.name,
                args: self.args,
            }),
        }
    }

    pub(super) fn activity(&self) -> ChatActivityKind {
        self.kind
            .and_then(|kind| self.classified_activity(kind))
            .unwrap_or_else(|| self.inferred_activity())
    }

    fn classified_activity(&self, kind: ToolKind) -> Option<ChatActivityKind> {
        Some(match kind {
            ToolKind::Read => ChatActivityKind::ReadFile,
            ToolKind::Edit | ToolKind::Delete | ToolKind::Move => ChatActivityKind::WriteFile,
            ToolKind::Search => ChatActivityKind::Search,
            ToolKind::Execute => ChatActivityKind::Command,
            ToolKind::Think
                if ChatToolKind::from(ToolDescriptor {
                    name: self.name,
                    args: "",
                }) == ChatToolKind::Guardian =>
            {
                ChatActivityKind::Guardian
            }
            ToolKind::Think => ChatActivityKind::Thinking,
            ToolKind::Fetch => ChatActivityKind::Browser,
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
        match ChatToolKind::from(ToolDescriptor {
            name: self.name,
            args: self.args,
        }) {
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
