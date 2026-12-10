use crate::{GalleryCheckedRequest, GalleryClickRequest, GalleryUiState, Story};
use dioxus::prelude::*;
use vmux_ui::components::diff_viewer::{DiffLine, DiffLineKind, DiffViewMode, DiffViewer};
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};
use vmux_ui::components::markdown_view::MarkdownView;
use vmux_ui::hooks::send;

#[component]
pub(crate) fn ViewersPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let logs: Vec<LogEntry> = (1..=80)
        .map(|line| LogEntry {
            line,
            timestamp: format!("14:20:{:02}", line % 60),
            level: match line % 5 {
                0 => LogLevel::Error,
                1 => LogLevel::Warn,
                2 => LogLevel::Debug,
                3 => LogLevel::Trace,
                _ => LogLevel::Info,
            },
            message: format!("ecs tick #{line} dispatched query cache update"),
        })
        .collect();
    let diff_lines = vec![
        DiffLine {
            kind: DiffLineKind::HunkHeader,
            old_line: None,
            new_line: None,
            content: "@@ -10,4 +10,5 @@ fn sync_state()".into(),
        },
        DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(10),
            new_line: Some(10),
            content: "let mut app = App::new();".into(),
        },
        DiffLine {
            kind: DiffLineKind::Deleted,
            old_line: Some(11),
            new_line: None,
            content: "app.add_plugins(LegacyPlugin);".into(),
        },
        DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(11),
            content: "app.add_plugins((ToastPlugin, TabsPlugin));".into(),
        },
        DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(12),
            content: "app.add_plugins(QueryPlugin::<Items>::default());".into(),
        },
    ];
    let sample_md = "# Vmux MarkdownView\n\nRenders **bold**, *italic*, `inline code`, and [links](https://vmux.ai).\n\n- Pure Data ECS\n- Dumb UI clients\n\n```rust\napp.add_plugins(ToastPlugin);\n```";
    let diff_mode = if state.checked {
        DiffViewMode::Split
    } else {
        DiffViewMode::Unified
    };

    rsx! {
        fieldset { disabled: state.disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::LogViewer => rsx! {
                    LogViewer {
                        entries: logs,
                        filter: state.text.clone(),
                        follow_tail: state.checked,
                        on_toggle_follow: move |checked| {
                            let _ = send(&GalleryCheckedRequest { revision, checked });
                        },
                    }
                },
                Story::MarkdownView => rsx! {
                    MarkdownView {
                        source: sample_md.to_string(),
                        on_link_click: move |href| {
                            let _ = send(&GalleryClickRequest {
                                revision,
                                label: format!("MarkdownView.link:{href}"),
                            });
                        },
                    }
                },
                Story::DiffViewer => rsx! {
                    DiffViewer {
                        title: "crates/sdk/vmux_ecs/src/lib.rs".to_string(),
                        lines: diff_lines,
                        mode: diff_mode,
                        on_mode_change: move |mode| {
                            let _ = send(&GalleryCheckedRequest {
                                revision,
                                checked: mode == DiffViewMode::Split,
                            });
                        },
                    }
                },
                _ => rsx! {},
            }
        }
    }
}
