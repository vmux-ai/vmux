use vmux_api::chat::{ChatActivityKind, ChatToolKind};
use vmux_api::session::ToolKind;
use vmux_ui::LanguageIconPath;

use super::kind::ToolDescriptor;
use super::paths::ToolArgumentPaths;

#[derive(Clone, Copy)]
pub(super) struct ToolClassification<'a> {
    pub(super) kind: Option<ToolKind>,
    pub(super) name: &'a str,
    pub(super) args: &'a str,
}

impl From<ToolClassification<'_>> for ChatToolKind {
    fn from(classification: ToolClassification<'_>) -> Self {
        match classification.kind {
            Some(ToolKind::Think)
                if Self::from(ToolDescriptor {
                    name: classification.name,
                    args: "",
                }) == Self::Guardian =>
            {
                Self::Guardian
            }
            Some(ToolKind::Read) => {
                if bool::from(ToolArgumentPaths(classification.args)) {
                    Self::ReadSkill
                } else {
                    Self::ReadFile
                }
            }
            Some(ToolKind::Edit | ToolKind::Delete | ToolKind::Move) => Self::WriteFile,
            Some(ToolKind::Search) => Self::Search,
            Some(ToolKind::Execute) => Self::Command,
            Some(ToolKind::Fetch) => Self::Browser,
            Some(ToolKind::Think | ToolKind::SwitchMode) => Self::Other,
            _ => Self::from(ToolDescriptor {
                name: classification.name,
                args: classification.args,
            }),
        }
    }
}

impl From<ToolClassification<'_>> for ChatActivityKind {
    fn from(classification: ToolClassification<'_>) -> Self {
        if let Some(kind) = classification.kind {
            let classified = match kind {
                ToolKind::Read => Some(Self::ReadFile),
                ToolKind::Edit | ToolKind::Delete | ToolKind::Move => Some(Self::WriteFile),
                ToolKind::Search => Some(Self::Search),
                ToolKind::Execute => Some(Self::Command),
                ToolKind::Think
                    if ChatToolKind::from(ToolDescriptor {
                        name: classification.name,
                        args: "",
                    }) == ChatToolKind::Guardian =>
                {
                    Some(Self::Guardian)
                }
                ToolKind::Think => Some(Self::Thinking),
                ToolKind::Fetch => Some(Self::Browser),
                _ => None,
            };
            if let Some(activity) = classified {
                return activity;
            }
        }
        if let Some(path) = String::try_from(ToolArgumentPaths(classification.args))
            .ok()
            .and_then(|path| LanguageIconPath::try_from(path.as_str()).ok())
        {
            return Self::Language(String::from(path));
        }
        if let Some(path) = classification
            .name
            .split_whitespace()
            .chain(classification.args.split_whitespace())
            .find_map(|token| LanguageIconPath::try_from(token).ok())
        {
            return Self::Language(String::from(path));
        }
        match ChatToolKind::from(ToolDescriptor {
            name: classification.name,
            args: classification.args,
        }) {
            ChatToolKind::Guardian => Self::Guardian,
            ChatToolKind::ReadFile | ChatToolKind::ReadSkill => Self::ReadFile,
            ChatToolKind::WriteFile => Self::WriteFile,
            ChatToolKind::Layout => Self::Layout,
            ChatToolKind::Worktree => Self::Worktree,
            ChatToolKind::Image => Self::Image,
            ChatToolKind::Screenshot => Self::Screenshot,
            ChatToolKind::OpenPage => Self::OpenPage,
            ChatToolKind::Browser => Self::Browser,
            ChatToolKind::Search => Self::Search,
            ChatToolKind::Command => Self::Command,
            ChatToolKind::Other => Self::Tool,
        }
    }
}
