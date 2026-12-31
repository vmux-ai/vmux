use vmux_api::session::SessionRoute;
use vmux_api::workflow::ActiveWorkflowRunRow;
use vmux_ui::i18n::translate;
use vmux_ui::icon::LineIcon;

use crate::event::ActiveSession;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TabAction {
    pub(super) id: &'static str,
    pub(super) label_key: &'static str,
    pub(super) icon: LineIcon,
    pub(super) prompt: String,
}

pub(super) struct TabActions<'a>(pub(super) &'a str);

impl From<TabActions<'_>> for Vec<TabAction> {
    fn from(actions: TabActions<'_>) -> Self {
        let url = actions.0.trim();
        if url.starts_with("https://") || url.starts_with("http://") {
            vec![
                TabAction {
                    id: "summarize-page",
                    label_key: "layout-tab-action-summarize-page",
                    icon: LineIcon::MessagesRound,
                    prompt: format!("Summarize the page at {url}"),
                },
                TabAction {
                    id: "extract-page",
                    label_key: "layout-tab-action-extract-page",
                    icon: LineIcon::List,
                    prompt: format!("Extract key facts and structured data from {url}"),
                },
                TabAction {
                    id: "inspect-page",
                    label_key: "layout-tab-action-inspect-page",
                    icon: LineIcon::Search,
                    prompt: format!("Inspect {url} for errors, layout issues, or broken behavior"),
                },
            ]
        } else if url.starts_with("file://") {
            vec![
                TabAction {
                    id: "explain-file",
                    label_key: "layout-tab-action-explain-file",
                    icon: LineIcon::MessagesRound,
                    prompt: format!("Explain the code in {url}"),
                },
                TabAction {
                    id: "review-file",
                    label_key: "layout-tab-action-review-file",
                    icon: LineIcon::ShieldCheck,
                    prompt: format!("Review {url} for bugs, edge cases, and improvements"),
                },
                TabAction {
                    id: "test-file",
                    label_key: "layout-tab-action-test-file",
                    icon: LineIcon::Check,
                    prompt: format!("Write targeted unit tests for {url}"),
                },
            ]
        } else if url.starts_with("vmux://terminal") {
            vec![
                TabAction {
                    id: "diagnose-terminal",
                    label_key: "layout-tab-action-diagnose-terminal",
                    icon: LineIcon::Terminal,
                    prompt: "Diagnose the latest output and errors in this terminal".to_string(),
                },
                TabAction {
                    id: "explain-command",
                    label_key: "layout-tab-action-explain-command",
                    icon: LineIcon::Search,
                    prompt: "Explain the last command and its output in this terminal".to_string(),
                },
            ]
        } else if url.starts_with("git://") {
            vec![
                TabAction {
                    id: "review-diff",
                    label_key: "layout-tab-action-review-diff",
                    icon: LineIcon::GitBranch,
                    prompt: "Review the current Git diff for regressions and edge cases"
                        .to_string(),
                },
                TabAction {
                    id: "commit-summary",
                    label_key: "layout-tab-action-commit-summary",
                    icon: LineIcon::List,
                    prompt: "Draft a concise commit message for the current changes".to_string(),
                },
            ]
        } else {
            vec![TabAction {
                id: "ask-tab",
                label_key: "layout-tab-action-ask-tab",
                icon: LineIcon::MessagesRound,
                prompt: if url.is_empty() {
                    "Help me with the current workspace".to_string()
                } else {
                    format!("Help me inspect and work on {url}")
                },
            }]
        }
    }
}

pub(super) struct TabContextLabel<'a>(pub(super) &'a str);

impl From<TabContextLabel<'_>> for String {
    fn from(label: TabContextLabel<'_>) -> Self {
        let trimmed = label.0.trim();
        if let Some(rest) = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
        {
            rest.split('/').next().unwrap_or(rest).to_string()
        } else if let Some(path) = trimmed.strip_prefix("file://") {
            path.rsplit('/')
                .find(|segment| !segment.is_empty())
                .unwrap_or("file")
                .to_string()
        } else if let Some(rest) = trimmed.strip_prefix("vmux://") {
            rest.split('/').next().unwrap_or(rest).to_string()
        } else {
            String::new()
        }
    }
}

pub(super) struct SessionIdentity<'a>(
    pub(super) Option<&'a ActiveSession>,
    pub(super) Option<&'a ActiveWorkflowRunRow>,
    pub(super) &'a str,
);

impl From<SessionIdentity<'_>> for (String, String) {
    fn from(identity: SessionIdentity<'_>) -> Self {
        if let Some(session) = identity.0 {
            let seed = match SessionRoute::try_from(session.page.url.as_str()).ok() {
                Some(SessionRoute::Session(id)) => id.0,
                _ => session.page.url.clone(),
            };
            let title = if session.page.title.trim().is_empty() {
                translate("layout-agent-workflows")
            } else {
                session.page.title.clone()
            };
            return (seed, title);
        }
        if let Ok(SessionRoute::Session(id)) = SessionRoute::try_from(identity.2) {
            return (id.0, translate("layout-agent-workflows"));
        }
        if let Some(run) = identity.1 {
            return (run.run_id.clone(), run.title.clone());
        }
        (
            "vmux-session".to_string(),
            translate("layout-agent-workflows"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_actions_adapt_to_web_file_terminal_and_git_urls() {
        let web = Vec::from(TabActions("https://github.com/vmux-ai/vmux"));
        assert_eq!(web.len(), 3);
        assert_eq!(web[0].id, "summarize-page");

        let file = Vec::from(TabActions("file:///work/main.rs"));
        assert_eq!(file.len(), 3);
        assert_eq!(file[0].id, "explain-file");

        let term = Vec::from(TabActions("vmux://terminal/1"));
        assert_eq!(term.len(), 2);
        assert_eq!(term[0].id, "diagnose-terminal");

        let git = Vec::from(TabActions("git:///work"));
        assert_eq!(git.len(), 2);
        assert_eq!(git[0].id, "review-diff");
    }

    #[test]
    fn session_identity_prefers_active_session_id_seed() {
        let session = ActiveSession {
            page: crate::event::StackNode {
                id: 1,
                title: "ECS plugin layout".to_string(),
                url: "vmux://sessions/sess-42".to_string(),
                icon: vmux_api::PageIcon::None,
                bg_color: None,
                is_active: true,
                is_loading: false,
                agent_id: None,
                is_dirty: false,
            },
            task: None,
            agent: None,
            project: None,
            boundary: None,
            pane_id: 1,
        };
        let (seed, title): (String, String) =
            SessionIdentity(Some(&session), None, "https://example.com").into();
        assert_eq!(seed, "sess-42");
        assert_eq!(title, "ECS plugin layout");
    }
}
