use crate::{
    GalleryCheckedRequest, GalleryClickRequest, GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::diff_viewer::{DiffLine, DiffLineKind, DiffViewMode, DiffViewer};
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};
use vmux_ui::components::markdown_view::MarkdownView;
use vmux_ui::components::stream_log_viewer::{StreamLogLine, StreamLogViewer};
use vmux_ui::components::structured_data_viewer::{StructuredDataViewer, StructuredValue};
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

    let disabled = state.disabled;
    rsx! {
        fieldset { disabled, class: "mx-auto w-full max-w-3xl space-y-6",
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
                Story::StreamLogViewer => rsx! { StreamLogViewerShowcase { state } },
                Story::StructuredDataViewer => rsx! { StructuredDataViewerShowcase { state } },
                _ => rsx! {},
            }
        }
    }
}

#[component]
fn StreamLogViewerShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let lines: Vec<StreamLogLine> = (1..=120)
        .map(|idx| StreamLogLine {
            id: idx as u64,
            line_number: idx,
            timestamp: format!("14:20:{:02}.{:03}", idx % 60, (idx * 37) % 1000),
            level: match idx % 5 {
                0 => LogLevel::Error,
                1 => LogLevel::Warn,
                2 => LogLevel::Debug,
                3 => LogLevel::Trace,
                _ => LogLevel::Info,
            },
            source: if idx % 2 == 0 {
                "host→ui".into()
            } else {
                "ecs".into()
            },
            message: format!("stream tick #{idx} synchronized query cache"),
        })
        .collect();

    rsx! {
        StreamLogViewer {
            lines,
            search_query: state.text.clone(),
            on_search_change: move |text| {
                let _ = send(&GalleryTextRequest { revision, text });
            },
            follow_tail: state.checked,
            on_toggle_follow: move |checked| {
                let _ = send(&GalleryCheckedRequest { revision, checked });
            },
            on_toggle_level: move |level: LogLevel| {
                let _ = send(&GalleryClickRequest {
                    revision,
                    label: format!("StreamLogViewer.level:{}", level.badge_label()),
                });
            },
            on_jump_to_bottom: move |_| {
                let _ = send(&GalleryCheckedRequest {
                    revision,
                    checked: true,
                });
            },
            streaming: state.checked,
            viewport_height: 300.0,
        }
    }
}

#[component]
fn StructuredDataViewerShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let value = StructuredValue::Object(vec![
        ("runtime".into(), StructuredValue::String("desktop".into())),
        ("entities".into(), StructuredValue::Number("142".into())),
        (
            "mutation_unlocked".into(),
            StructuredValue::Bool(state.checked),
        ),
        (
            "plugins".into(),
            StructuredValue::Array(vec![
                StructuredValue::String("InspectorPlugin".into()),
                StructuredValue::String("HistoryPlugin".into()),
                StructuredValue::String("GalleryPlugin".into()),
            ]),
        ),
        (
            "metrics".into(),
            StructuredValue::Object(vec![
                ("frame_ms".into(), StructuredValue::Number("3.4".into())),
                ("dropped".into(), StructuredValue::Null),
            ]),
        ),
    ]);

    rsx! {
        StructuredDataViewer {
            value,
            root_label: "world".to_string(),
            default_expanded_depth: if state.checked { 3 } else { 1 },
            on_select_path: move |path| {
                let _ = send(&GalleryClickRequest {
                    revision,
                    label: format!("StructuredDataViewer.select:{path}"),
                });
            },
            on_copy_path: move |path| {
                let _ = send(&GalleryClickRequest {
                    revision,
                    label: format!("StructuredDataViewer.copy_path:{path}"),
                });
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn viewers_preview_renders_stream_log_and_structured_data_viewers() {
        for (story, expected_marker) in [
            (Story::StreamLogViewer, "data-vmux-stream-log-viewer"),
            (Story::StructuredDataViewer, "data-vmux-structured-data"),
        ] {
            let state = GalleryUiState {
                story,
                checked: true,
                ..Default::default()
            };
            let mut dom = VirtualDom::new_with_props(ViewersPreview, ViewersPreviewProps { state });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(expected_marker),
                "expected {expected_marker} for {story:?}, got: {html}"
            );
        }
    }
}
