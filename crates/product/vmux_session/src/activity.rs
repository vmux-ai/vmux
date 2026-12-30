use vmux_api::chat::{ChatActivityKind, ChatToolKind, ExploreStep};
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;

pub struct ToolPresentation {
    pub label: String,
}

impl From<&[ExploreStep]> for ToolPresentation {
    fn from(steps: &[ExploreStep]) -> Self {
        let mut kind = ChatToolKind::ReadFile;
        for step in steps {
            if !matches!(step, ExploreStep::Read { .. }) {
                kind = ChatToolKind::Search;
                break;
            }
        }
        Self::from((kind, ""))
    }
}

impl From<(ChatToolKind, &str)> for ToolPresentation {
    fn from((kind, fallback): (ChatToolKind, &str)) -> Self {
        if fallback
            .rsplit(['.', ':', '_', ' '])
            .next()
            .is_some_and(|name| name.eq_ignore_ascii_case("sleep"))
        {
            return Self {
                label: translate("agent-tool-slept"),
            };
        }
        let label = match kind {
            ChatToolKind::Guardian => translate("agent-tool-guardian-review"),
            ChatToolKind::ReadSkill => "Read skill".into(),
            ChatToolKind::ReadFile => translate("agent-tool-read-files"),
            ChatToolKind::WriteFile => translate("agent-edited"),
            ChatToolKind::Layout => translate("schema-layout"),
            ChatToolKind::Worktree if fallback == "select project" => "Select project".into(),
            ChatToolKind::Worktree => translate("layout-worktree"),
            ChatToolKind::Image | ChatToolKind::Screenshot => translate("agent-tool-viewed-image"),
            ChatToolKind::OpenPage | ChatToolKind::Browser => translate("agent-tool-used-browser"),
            ChatToolKind::Search => translate("agent-tool-explored"),
            ChatToolKind::Command => translate("agent-tool-ran-commands"),
            ChatToolKind::Other => {
                let mut characters = fallback.trim().chars();
                match characters.next() {
                    Some(first) => {
                        let mut result = first.to_uppercase().to_string();
                        result.push_str(characters.as_str());
                        result
                    }
                    None => String::new(),
                }
            }
        };
        if label.trim().is_empty() {
            return Self {
                label: translate("agent-tool-calling"),
            };
        }
        Self { label }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityIcon {
    Thinking,
    Writing,
    Installing,
    Awaiting,
    Language(String),
    ReadFile,
    WriteFile,
    Layout,
    Worktree,
    Search,
    Image,
    Screenshot,
    OpenPage,
    Command,
    Browser,
    Guardian,
    Subagent,
    Tool,
    Output,
    Error,
    Plan,
    Diff,
    Reconnect,
}

impl TryFrom<&ActivityIcon> for LineIcon {
    type Error = ();

    fn try_from(activity: &ActivityIcon) -> Result<Self, Self::Error> {
        let icon = match activity {
            ActivityIcon::Language(_) => return Err(()),
            ActivityIcon::Thinking => Self::Brain,
            ActivityIcon::Writing | ActivityIcon::WriteFile => Self::Pencil,
            ActivityIcon::Installing => Self::Package,
            ActivityIcon::Awaiting => Self::Clock,
            ActivityIcon::ReadFile => Self::BookOpen,
            ActivityIcon::Layout => Self::Layout,
            ActivityIcon::Worktree => Self::GitBranch,
            ActivityIcon::Search => Self::Search,
            ActivityIcon::Image => Self::Image,
            ActivityIcon::Screenshot => Self::Camera,
            ActivityIcon::OpenPage => Self::ExternalLink,
            ActivityIcon::Command => Self::Terminal,
            ActivityIcon::Browser => Self::Globe,
            ActivityIcon::Guardian => Self::ShieldCheck,
            ActivityIcon::Subagent => Self::Users,
            ActivityIcon::Tool => Self::Wrench,
            ActivityIcon::Output => Self::FileOutput,
            ActivityIcon::Error => Self::AlertCircle,
            ActivityIcon::Plan => Self::Notebook,
            ActivityIcon::Diff => Self::File,
            ActivityIcon::Reconnect => Self::Wifi,
        };
        Ok(icon)
    }
}

impl From<ChatActivityKind> for ActivityIcon {
    fn from(kind: ChatActivityKind) -> Self {
        match kind {
            ChatActivityKind::None | ChatActivityKind::Thinking => Self::Thinking,
            ChatActivityKind::Writing => Self::Writing,
            ChatActivityKind::Installing => Self::Installing,
            ChatActivityKind::Awaiting => Self::Awaiting,
            ChatActivityKind::Language(path) => Self::Language(path),
            ChatActivityKind::ReadFile => Self::ReadFile,
            ChatActivityKind::WriteFile => Self::WriteFile,
            ChatActivityKind::Layout => Self::Layout,
            ChatActivityKind::Worktree => Self::Worktree,
            ChatActivityKind::Search => Self::Search,
            ChatActivityKind::Image => Self::Image,
            ChatActivityKind::Screenshot => Self::Screenshot,
            ChatActivityKind::OpenPage => Self::OpenPage,
            ChatActivityKind::Command => Self::Command,
            ChatActivityKind::Browser => Self::Browser,
            ChatActivityKind::Guardian => Self::Guardian,
            ChatActivityKind::Subagent => Self::Subagent,
            ChatActivityKind::Tool => Self::Tool,
            ChatActivityKind::Output => Self::Output,
            ChatActivityKind::Error => Self::Error,
            ChatActivityKind::Plan => Self::Plan,
            ChatActivityKind::Diff => Self::Diff,
            ChatActivityKind::Reconnect => Self::Reconnect,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_icons_follow_host_projection() {
        assert_eq!(
            ActivityIcon::from(ChatActivityKind::Guardian),
            ActivityIcon::Guardian
        );
        assert_eq!(
            ActivityIcon::from(ChatActivityKind::Language("language.py".into())),
            ActivityIcon::Language("language.py".into())
        );
        assert_eq!(
            ActivityIcon::from(ChatActivityKind::Reconnect),
            ActivityIcon::Reconnect
        );
    }

    #[test]
    fn tool_labels_translate_typed_kinds_and_keep_fallbacks() {
        assert_eq!(
            ToolPresentation::from((ChatToolKind::ReadSkill, "read file")).label,
            "Read skill"
        );
        assert_eq!(
            ToolPresentation::from((ChatToolKind::Other, "custom tool")).label,
            "Custom tool"
        );
        for name in ["sleep", "clock.sleep", "mcp__clock__sleep"] {
            assert_eq!(
                ToolPresentation::from((ChatToolKind::Other, name)).label,
                translate("agent-tool-slept")
            );
        }
    }
}
