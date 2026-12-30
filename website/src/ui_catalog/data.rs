use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::data_table::{DataTable, DataTableColumn, DataTableRow, SortSpec};
use vmux_ui::components::diff_viewer::{DiffLine, DiffLineKind, DiffViewMode, DiffViewer};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::kanban::{KanbanBoard, KanbanCard, KanbanColumn};
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};
use vmux_ui::components::property_grid::{PropertyEntry, PropertyGrid};
use vmux_ui::components::timeline::{Timeline, TimelineEntry, TimelineTone};
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::hooks::use_clipboard_copy;
use crate::site::SectionAnchorButton;

use super::ShowcaseSection;

const CODE_DATA_TABLE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::data_table::{DataTable, DataTableColumn, DataTableRow, SortSpec};

#[component]
fn ServiceTable() -> Element {
    let mut sort = use_signal(|| Option::<SortSpec>::None);
    let filter = use_signal(String::new);
    let columns = vec![
        DataTableColumn { id: "service".into(), label: "Service".into(), sortable: true, ..DataTableColumn::default() },
        DataTableColumn { id: "p95".into(), label: "p95 (ms)".into(), sortable: true, ..DataTableColumn::default() },
    ];
    let rows = vec![
        DataTableRow { id: "1".into(), cells: vec!["pulse-api".into(), "18".into()] },
        DataTableRow { id: "2".into(), cells: vec!["auth-gateway".into(), "24".into()] },
    ];
    rsx! {
        DataTable {
            columns,
            rows,
            sort: sort(),
            on_sort_change: move |next| sort.set(next),
            filter: filter(),
        }
    }
}"#;

const CODE_PROPERTY_GRID: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::property_grid::{PropertyEntry, PropertyGrid};

#[component]
fn ContainerProperties() -> Element {
    let entries = vec![
        PropertyEntry { key: "Image".into(), value: "postgres:16-alpine".into(), monospace: true },
        PropertyEntry { key: "Port".into(), value: "127.0.0.1:5432".into(), monospace: true },
    ];
    rsx! {
        PropertyGrid { title: "Container".into(), entries }
    }
}"#;

const CODE_DIFF_VIEWER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::diff_viewer::{DiffLine, DiffLineKind, DiffViewMode, DiffViewer};

#[component]
fn RouterDiff() -> Element {
    let mut mode = use_signal(|| DiffViewMode::Unified);
    let lines = vec![
        DiffLine { kind: DiffLineKind::Hunk, old_line: None, new_line: None, text: "@@ -40,3 +40,3 @@".into() },
        DiffLine { kind: DiffLineKind::Removed, old_line: Some(41), new_line: None, text: "let delay = base << shift;".into() },
        DiffLine { kind: DiffLineKind::Added, old_line: None, new_line: Some(41), text: "let delay = (base << shift).min(max_backoff);".into() },
    ];
    rsx! {
        DiffViewer {
            title: "src/router.rs".into(),
            lines,
            mode: mode(),
            on_mode_change: move |next| mode.set(next),
        }
    }
}"#;

const CODE_LOG_VIEWER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};

#[component]
fn RuntimeLogs() -> Element {
    let filter = use_signal(String::new);
    let min_level = use_signal(|| Option::<LogLevel>::None);
    let entries = vec![
        LogEntry { timestamp: "12:01:02".into(), level: LogLevel::Info, source: "vmux".into(), message: "Listening on 127.0.0.1:4173".into() },
        LogEntry { timestamp: "12:01:04".into(), level: LogLevel::Warn, source: "relay".into(), message: "Retrying peer handshake".into() },
    ];
    rsx! {
        LogViewer {
            entries,
            filter: filter(),
            highlight: filter(),
            min_level: min_level(),
        }
    }
}"#;

const CODE_KANBAN: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::kanban::{KanbanBoard, KanbanCard, KanbanColumn};

#[component]
fn SprintBoard() -> Element {
    let columns = vec![
        KanbanColumn {
            id: "in-progress".into(),
            title: "In Progress".into(),
            cards: vec![KanbanCard {
                id: "VMX-918".into(),
                title: "Cross-page annotations".into(),
                subtitle: Some("PR #1965".into()),
                badge: Some("High".into()),
            }],
        },
    ];
    rsx! {
        KanbanBoard { columns }
    }
}"#;

const CODE_TIMELINE: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::timeline::{Timeline, TimelineEntry, TimelineTone};

#[component]
fn ReleaseTimeline() -> Element {
    let entries = vec![
        TimelineEntry {
            id: "1".into(),
            title: "PR checks passed".into(),
            detail: Some("All 5,646 workspace tests green".into()),
            timestamp: "12:04".into(),
            tone: TimelineTone::Success,
        },
    ];
    rsx! {
        Timeline { entries }
    }
}"#;

#[component]
pub(super) fn DataViewersSections() -> Element {
    let mut table_filter = use_signal(String::new);
    let mut table_sort = use_signal(|| Option::<SortSpec>::None);
    let mut diff_mode = use_signal(|| DiffViewMode::Unified);
    let mut log_filter = use_signal(String::new);
    let mut log_level = use_signal(|| Option::<LogLevel>::None);
    let mut icon_filter = use_signal(String::new);
    let copy = use_clipboard_copy();
    let toast = use_toast();

    let columns = vec![
        DataTableColumn {
            id: "service".into(),
            label: "Service".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "region".into(),
            label: "Region".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "p95".into(),
            label: "p95 (ms)".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
        DataTableColumn {
            id: "status".into(),
            label: "Status".into(),
            sortable: true,
            ..DataTableColumn::default()
        },
    ];
    let rows = vec![
        DataTableRow {
            id: "1".into(),
            cells: vec![
                "pulse-api".into(),
                "eu-west-1".into(),
                "18".into(),
                "healthy".into(),
            ],
        },
        DataTableRow {
            id: "2".into(),
            cells: vec![
                "auth-gateway".into(),
                "eu-west-1".into(),
                "24".into(),
                "healthy".into(),
            ],
        },
        DataTableRow {
            id: "3".into(),
            cells: vec![
                "billing-worker".into(),
                "us-east-1".into(),
                "61".into(),
                "degraded".into(),
            ],
        },
        DataTableRow {
            id: "4".into(),
            cells: vec![
                "search-index".into(),
                "eu-west-1".into(),
                "14".into(),
                "healthy".into(),
            ],
        },
    ];

    let diff_lines = vec![
        DiffLine { kind: DiffLineKind::HunkHeader, old_line: None, new_line: None, content: "@@ -14,5 +14,6 @@ pub fn backoff_delay_ms".into() },
        DiffLine { kind: DiffLineKind::Context, old_line: Some(14), new_line: Some(14), content: "pub fn backoff_delay_ms(policy: &RetryPolicy, attempt: u8) -> u64 {".into() },
        DiffLine { kind: DiffLineKind::Deleted, old_line: Some(15), new_line: None, content: "    policy.base_backoff_ms * u64::from(attempt.max(1))".into() },
        DiffLine { kind: DiffLineKind::Added, old_line: None, new_line: Some(15), content: "    let shift = u32::from(attempt.saturating_sub(1).min(6));".into() },
        DiffLine { kind: DiffLineKind::Added, old_line: None, new_line: Some(16), content: "    policy.base_backoff_ms.saturating_mul(1u64 << shift).min(policy.max_backoff_ms)".into() },
        DiffLine { kind: DiffLineKind::Context, old_line: Some(16), new_line: Some(17), content: "}".into() },
    ];

    let logs = vec![
        LogEntry {
            line: 1,
            timestamp: "12:01:02".into(),
            level: LogLevel::Info,
            message: "vmux service listening on unix://~/.vmux/service.sock".into(),
        },
        LogEntry {
            line: 2,
            timestamp: "12:01:03".into(),
            level: LogLevel::Debug,
            message: "loaded 14 feature manifests into ECS registry".into(),
        },
        LogEntry {
            line: 3,
            timestamp: "12:01:05".into(),
            level: LogLevel::Warn,
            message: "billing-worker p95 latency exceeded 50ms threshold".into(),
        },
        LogEntry {
            line: 4,
            timestamp: "12:01:06".into(),
            level: LogLevel::Error,
            message: "retrying upstream webhook connection (attempt 2/4)".into(),
        },
    ];

    let mut columns_kanban = use_signal(|| {
        vec![
            KanbanColumn {
                id: "todo".into(),
                title: "Backlog".into(),
                cards: vec![KanbanCard {
                    id: "c1".into(),
                    title: "Add exponential jitter".into(),
                    subtitle: Some("src/router.rs".into()),
                    badge: Some("P1".into()),
                }],
            },
            KanbanColumn {
                id: "progress".into(),
                title: "In Progress".into(),
                cards: vec![KanbanCard {
                    id: "c2".into(),
                    title: "Live UI Component Library".into(),
                    subtitle: Some("vmux_ui".into()),
                    badge: Some("UI".into()),
                }],
            },
            KanbanColumn {
                id: "done".into(),
                title: "Done".into(),
                cards: vec![KanbanCard {
                    id: "c3".into(),
                    title: "6 semantic oklch themes".into(),
                    subtitle: Some("theme.css".into()),
                    badge: Some("OK".into()),
                }],
            },
        ]
    });

    let timeline_entries = vec![
        TimelineEntry {
            id: "t1".into(),
            title: "Session started (Claude Code)".into(),
            detail: Some("Attached pulse-api worktree".into()),
            timestamp: "12:00".into(),
            tone: TimelineTone::Primary,
        },
        TimelineEntry {
            id: "t2".into(),
            title: "Tool approval granted".into(),
            detail: Some("cargo test -p vmux_ui --lib".into()),
            timestamp: "12:01".into(),
            tone: TimelineTone::Success,
        },
        TimelineEntry {
            id: "t3".into(),
            title: "Rate-limit warning".into(),
            detail: Some("Applied exponential backoff".into()),
            timestamp: "12:02".into(),
            tone: TimelineTone::Warning,
        },
    ];

    let icon_needle = icon_filter().trim().to_ascii_lowercase();
    let matching_icons: Vec<&'static str> = LineIcon::VARIANT_NAMES
        .iter()
        .copied()
        .filter(|name| icon_needle.is_empty() || name.to_ascii_lowercase().contains(&icon_needle))
        .collect();

    rsx! {
        ShowcaseSection {
            slug: "data-table",
            category: "Data",
            title: "DataTable",
            description: "Virtualized, sortable, filterable table used in SQL Explorer, ECS Inspector, and task lists.",
            code: CODE_DATA_TABLE,
            preview: rsx! {
                div { class: "space-y-3 rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "max-w-xs",
                        Input {
                            size: InputSize::Sm,
                            value: table_filter(),
                            placeholder: "Filter services...",
                            oninput: move |e: FormEvent| table_filter.set(e.value()),
                        }
                    }
                    DataTable {
                        columns,
                        rows,
                        sort: table_sort(),
                        on_sort_change: move |next| table_sort.set(next),
                        filter: table_filter(),
                        viewport_height: 170.0,
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "property-grid",
            category: "Data",
            title: "PropertyGrid",
            description: "Compact key-value metadata inspector for containers, ECS entities, and workspace details.",
            code: CODE_PROPERTY_GRID,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    PropertyGrid {
                        title: "vmux-demo-web-1".to_string(),
                        entries: vec![
                            PropertyEntry { key: "status".into(), label: "Status".into(), value: "Running".into(), monospace: false },
                            PropertyEntry { key: "image".into(), label: "Image".into(), value: "nginx:1.31-alpine".into(), monospace: true },
                            PropertyEntry { key: "ports".into(), label: "Ports".into(), value: "127.0.0.1:8080 -> 80/tcp".into(), monospace: true },
                        ],
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "diff-viewer",
            category: "Data",
            title: "DiffViewer",
            description: "Unified and Split code diff viewer using semantic `--git-added` and `--git-removed` tokens.",
            code: CODE_DIFF_VIEWER,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    DiffViewer {
                        title: "src/router.rs".to_string(),
                        lines: diff_lines,
                        mode: diff_mode(),
                        on_mode_change: move |m| diff_mode.set(m),
                        viewport_height: 180.0,
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "log-viewer",
            category: "Data",
            title: "LogViewer",
            description: "Virtualized log stream viewer with text filtering, match highlighting, and severity thresholds.",
            code: CODE_LOG_VIEWER,
            preview: rsx! {
                div { class: "space-y-3 rounded-2xl border border-border bg-surface/60 p-6",
                    div { class: "flex flex-wrap items-center gap-3",
                        div { class: "min-w-[12rem] flex-1 max-w-xs",
                            Input {
                                size: InputSize::Sm,
                                value: log_filter(),
                                placeholder: "Filter logs...",
                                oninput: move |e: FormEvent| log_filter.set(e.value()),
                            }
                        }
                        div { class: "flex items-center gap-1",
                            for (label, val) in [("all", None), ("info+", Some(LogLevel::Info)), ("warn+", Some(LogLevel::Warn)), ("error", Some(LogLevel::Error))] {
                                Button {
                                    key: "{label}",
                                    variant: if log_level() == val { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| log_level.set(val),
                                    "{label}"
                                }
                            }
                        }
                    }
                    LogViewer {
                        entries: logs,
                        filter: log_filter(),
                        highlight: log_filter(),
                        min_level: log_level(),
                        viewport_height: 150.0,
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "kanban",
            category: "Data",
            title: "KanbanBoard",
            description: "Multi-column task board built on pure ECS task entities.",
            code: CODE_KANBAN,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    KanbanBoard {
                        columns: columns_kanban(),
                        on_move_card: move |intent: vmux_ui::components::kanban::KanbanMoveIntent| {
                            let mut cols = columns_kanban();
                            let mut moved = None;
                            for col in &mut cols {
                                if let Some(idx) = col.cards.iter().position(|c| c.id == intent.card_id) {
                                    moved = Some(col.cards.remove(idx));
                                    break;
                                }
                            }
                            if let Some(card) = moved
                                && let Some(dest) = cols.iter_mut().find(|c| c.id == intent.target_column_id)
                            {
                                let idx = intent.target_index.min(dest.cards.len());
                                dest.cards.insert(idx, card);
                                columns_kanban.set(cols);
                            }
                        },
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "timeline",
            category: "Data",
            title: "Timeline",
            description: "Chronological activity timeline for Session turns, CI stages, and ECS trace events.",
            code: CODE_TIMELINE,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 p-6",
                    Timeline { entries: timeline_entries }
                }
            },
        }

        section { id: "icons", "data-ui-section": "icons", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div {
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Icons" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "Line Icons" }
                        SectionAnchorButton { id: "icons".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        crate::ui_catalog::InlineText { text: "Zero-dependency inline SVG icons exposed via `vmux_ui::icon::LineIcon`. Click any icon to copy its enum variant.".to_string() }
                    }
                }
                div { class: "w-full max-w-xs",
                    Input {
                        size: InputSize::Sm,
                        value: icon_filter(),
                        placeholder: "Search icons (e.g. git, terminal)...",
                        oninput: move |e: FormEvent| icon_filter.set(e.value()),
                    }
                }
            }
            div { class: "mt-5 grid grid-cols-2 gap-2 sm:grid-cols-4 md:grid-cols-6",
                for name in matching_icons {
                    if let Ok(icon) = name.parse::<LineIcon>() {
                        button {
                            key: "{name}",
                            r#type: "button",
                            class: "flex flex-col items-center justify-center gap-2 rounded-xl border border-border bg-surface/60 px-2 py-3 text-text-muted transition-colors hover:border-border-strong hover:bg-surface hover:text-text",
                            onclick: move |_| {
                                let snippet = format!("LineIcon::{name}");
                                copy(snippet.clone());
                                toast.success(
                                    format!("Copied {snippet}"),
                                    ToastOptions::new(),
                                );
                            },
                            LineIconView { icon, class: "size-5".to_string() }
                            span { class: "max-w-full truncate font-mono text-[10px]", "{name}" }
                        }
                    }
                }
            }
        }
        super::agent_logos::AgentLogosSection {}
    }
}
