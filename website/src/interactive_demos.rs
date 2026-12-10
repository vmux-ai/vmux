use dioxus::prelude::*;

use self::address_bar::AddressBarDemo;
use self::command_bar::{CommandBarDemo, CommandBarMode};
use self::compare_offline::{CompareSessionsDemo, OfflineSpaceDemo};
use self::explorers::{HttpExplorerDemo, SqlExplorerDemo};
use self::knowledge_note::{KnowledgeNoteDemo, KnowledgeTab};
use self::study_pdf::StudyPdfDemo;
use self::tasks_board::TasksBoardDemo;
use self::tool_approval::ToolApprovalDemo;
use crate::i18n::t;

mod address_bar;
mod address_bar_ecs;
mod command_bar;
mod compare_offline;
mod ecs_bridge;
mod explorers;
mod knowledge_note;
mod study_pdf;
mod tasks_board;
mod tool_approval;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum InteractiveDemoKind {
    AddressBar,
    AgentToolbar,
    CommandBarAll,
    CommandBarUrl,
    CommandBarPath,
    ToolApproval,
    KnowledgeEmbeds,
    KnowledgeKanban,
    StudyPdf,
    TasksBoard,
    HttpExplorer,
    SqlExplorer,
    CompareSessions,
    OfflineSpace,
}

impl InteractiveDemoKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "address-bar" => Ok(Self::AddressBar),
            "agent-toolbar" => Ok(Self::AgentToolbar),
            "command-bar-all" => Ok(Self::CommandBarAll),
            "command-bar-url" => Ok(Self::CommandBarUrl),
            "command-bar-path" => Ok(Self::CommandBarPath),
            "tool-approval" => Ok(Self::ToolApproval),
            "knowledge-embeds" => Ok(Self::KnowledgeEmbeds),
            "knowledge-kanban" => Ok(Self::KnowledgeKanban),
            "study-pdf" => Ok(Self::StudyPdf),
            "tasks-board" => Ok(Self::TasksBoard),
            "http-explorer" => Ok(Self::HttpExplorer),
            "sql-explorer" => Ok(Self::SqlExplorer),
            "compare-sessions" => Ok(Self::CompareSessions),
            "offline-space" => Ok(Self::OfflineSpace),
            other => Err(format!("unknown interactive component '{other}'")),
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::AddressBar => "address-bar",
            Self::AgentToolbar => "agent-toolbar",
            Self::CommandBarAll => "command-bar-all",
            Self::CommandBarUrl => "command-bar-url",
            Self::CommandBarPath => "command-bar-path",
            Self::ToolApproval => "tool-approval",
            Self::KnowledgeEmbeds => "knowledge-embeds",
            Self::KnowledgeKanban => "knowledge-kanban",
            Self::StudyPdf => "study-pdf",
            Self::TasksBoard => "tasks-board",
            Self::HttpExplorer => "http-explorer",
            Self::SqlExplorer => "sql-explorer",
            Self::CompareSessions => "compare-sessions",
            Self::OfflineSpace => "offline-space",
        }
    }
}

#[component]
pub fn InteractiveDemoStage(kind: InteractiveDemoKind, alt: String) -> Element {
    rsx! {
        div {
            "data-interactive-demo": "{kind.slug()}",
            role: "region",
            aria_label: "{alt}",
            class: "animate-panel-reveal flex min-h-[25rem] flex-col bg-bg text-text",
            div { class: "flex items-center justify-between gap-2 border-b border-border bg-surface/80 px-3.5 py-2",
                div { class: "flex items-center gap-1.5",
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                    span { class: "h-2.5 w-2.5 rounded-full bg-border-strong" }
                }
                span { class: "inline-flex items-center gap-1.5 rounded-full border border-border bg-bg px-2.5 py-0.5 font-mono text-[10px] font-medium text-text-muted",
                    span { class: "h-1.5 w-1.5 rounded-full bg-emerald-500" }
                    "{t(\"demo-interactive-badge\")}"
                }
            }
            div { class: "flex flex-1 flex-col p-4 sm:p-5",
                match kind {
                    InteractiveDemoKind::AddressBar => rsx! {
                        AddressBarDemo { open_agent_menu: false }
                    },
                    InteractiveDemoKind::AgentToolbar => rsx! {
                        AddressBarDemo { open_agent_menu: true }
                    },
                    InteractiveDemoKind::CommandBarAll => rsx! {
                        CommandBarDemo { initial_mode: CommandBarMode::All }
                    },
                    InteractiveDemoKind::CommandBarUrl => rsx! {
                        CommandBarDemo { initial_mode: CommandBarMode::Url }
                    },
                    InteractiveDemoKind::CommandBarPath => rsx! {
                        CommandBarDemo { initial_mode: CommandBarMode::Path }
                    },
                    InteractiveDemoKind::ToolApproval => rsx! {
                        ToolApprovalDemo {}
                    },
                    InteractiveDemoKind::KnowledgeEmbeds => rsx! {
                        KnowledgeNoteDemo { initial_tab: KnowledgeTab::Note }
                    },
                    InteractiveDemoKind::KnowledgeKanban => rsx! {
                        KnowledgeNoteDemo { initial_tab: KnowledgeTab::Kanban }
                    },
                    InteractiveDemoKind::StudyPdf => rsx! {
                        StudyPdfDemo {}
                    },
                    InteractiveDemoKind::TasksBoard => rsx! {
                        TasksBoardDemo {}
                    },
                    InteractiveDemoKind::HttpExplorer => rsx! {
                        HttpExplorerDemo {}
                    },
                    InteractiveDemoKind::SqlExplorer => rsx! {
                        SqlExplorerDemo {}
                    },
                    InteractiveDemoKind::CompareSessions => rsx! {
                        CompareSessionsDemo {}
                    },
                    InteractiveDemoKind::OfflineSpace => rsx! {
                        OfflineSpaceDemo {}
                    },
                }
            }
        }
    }
}
