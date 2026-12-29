use crate::clipboard::Clipboard;
use crate::cn::cn;
use crate::components::copy::CopyButton;
use crate::components::input::{Input, InputGroup, InputSize};
use crate::components::log_viewer::LogQuery;
use crate::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;
use std::fmt;

pub use crate::components::log_viewer::{LogLevel, TextHighlight};

const ALL_LOG_LEVELS: [LogLevel; 5] = [
    LogLevel::Trace,
    LogLevel::Debug,
    LogLevel::Info,
    LogLevel::Warn,
    LogLevel::Error,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamLogLine {
    pub id: u64,
    pub line_number: usize,
    pub timestamp: String,
    pub level: LogLevel,
    pub source: String,
    pub message: String,
}

impl fmt::Display for StreamLogLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.timestamp.is_empty() {
            write!(f, "{} ", self.timestamp)?;
        }
        write!(f, "[{}]", self.level.badge_label())?;
        if !self.source.is_empty() {
            write!(f, " [{}]", self.source)?;
        }
        write!(f, " {}", self.message)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamLogFilter {
    pub query: String,
    pub min_level: Option<LogLevel>,
    pub enabled_levels: Vec<LogLevel>,
}

#[component]
pub fn StreamLogViewer(
    lines: Vec<StreamLogLine>,
    #[props(default)] search_query: String,
    #[props(default)] search_placeholder: String,
    #[props(default)] on_search_change: Option<EventHandler<String>>,
    #[props(default)] enabled_levels: Vec<LogLevel>,
    #[props(default)] min_level: Option<LogLevel>,
    #[props(default)] on_toggle_level: Option<EventHandler<LogLevel>>,
    #[props(default = true)] follow_tail: bool,
    #[props(default)] on_toggle_follow: Option<EventHandler<bool>>,
    #[props(default)] on_jump_to_bottom: Option<EventHandler<()>>,
    #[props(default)] on_copy_line: Option<EventHandler<StreamLogLine>>,
    #[props(default)] streaming: bool,
    #[props(default = 3)] skeleton_tail_count: usize,
    #[props(default = 26.0)] row_height: f64,
    #[props(default = 360.0)] viewport_height: f64,
    #[props(default = 6)] overscan: usize,
    #[props(default)] empty_label: String,
    #[props(default)] follow_label: String,
    #[props(default)] jump_to_bottom_label: String,
    #[props(default)] class: String,
) -> Element {
    let level_enabled = |level: LogLevel| -> bool {
        if !enabled_levels.is_empty() {
            return enabled_levels.contains(&level);
        }
        if let Some(min) = min_level {
            return level >= min;
        }
        true
    };
    let needle = search_query.trim().to_lowercase();
    let visible: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            level_enabled(line.level)
                && (needle.is_empty()
                    || line.message.to_lowercase().contains(&needle)
                    || line.source.to_lowercase().contains(&needle))
        })
        .map(|(idx, _)| idx)
        .collect();
    let visible_len = visible.len();
    let total_len = lines.len();
    let scroll_to_index = (follow_tail && visible_len > 0).then(|| visible_len - 1);
    let copy_all: String = visible
        .iter()
        .filter_map(|&idx| lines.get(idx))
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let resolved_placeholder = if search_placeholder.is_empty() {
        translate("command-search")
    } else {
        search_placeholder
    };
    let resolved_empty = if empty_label.is_empty() {
        translate("log-viewer-empty")
    } else {
        empty_label
    };
    let resolved_follow = if follow_label.is_empty() {
        translate("log-viewer-follow")
    } else {
        follow_label
    };
    let resolved_jump = if jump_to_bottom_label.is_empty() {
        translate("common-show-more")
    } else {
        jump_to_bottom_label
    };

    let header = rsx! {
        div {
            "data-vmux-stream-log-header": "",
            class: "flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs text-muted-foreground backdrop-blur-xs",
            div { class: "flex flex-wrap items-center gap-1.5",
                for level in ALL_LOG_LEVELS {
                    {
                        let active = level_enabled(level);
                        let pill_class = if active {
                            cn([
                                "cursor-pointer rounded px-1.5 py-0.5 text-[10px] font-semibold transition-opacity",
                                level.badge_class(),
                            ])
                        } else {
                            "cursor-pointer rounded bg-surface-subtle px-1.5 py-0.5 text-[10px] font-semibold text-muted-foreground/50 opacity-60 transition-opacity hover:opacity-100".to_string()
                        };
                        rsx! {
                            button {
                                key: "{level.badge_label()}",
                                r#type: "button",
                                aria_pressed: active,
                                "data-vmux-log-level-pill": "{level.badge_label()}",
                                class: pill_class,
                                onclick: move |_| {
                                    if let Some(handler) = on_toggle_level {
                                        handler.call(level);
                                    }
                                },
                                "{level.badge_label()}"
                            }
                        }
                    }
                }
                if let Some(search_handler) = on_search_change {
                    div { class: "w-44",
                        InputGroup {
                            size: InputSize::Sm,
                            leading: rsx! {
                                span { class: "pl-1.5 text-muted-foreground",
                                    LineIconView { icon: LineIcon::Search, class: "size-3".to_string() }
                                }
                            },
                            Input {
                                size: InputSize::Sm,
                                r#type: "search",
                                value: "{search_query}",
                                placeholder: "{resolved_placeholder}",
                                aria_label: "{resolved_placeholder}",
                                oninput: move |event: FormEvent| search_handler.call(event.value()),
                            }
                        }
                    }
                }
            }
            div { class: "flex items-center gap-2",
                span { class: "font-mono tabular-nums", "{visible_len} / {total_len}" }
                if let Some(handler) = on_toggle_follow {
                    button {
                        r#type: "button",
                        aria_pressed: follow_tail,
                        "data-vmux-follow-tail": if follow_tail { "true" } else { "false" },
                        class: if follow_tail {
                            "cursor-pointer rounded-md bg-primary-subtle px-2 py-0.5 text-[11px] font-medium text-primary"
                        } else {
                            "cursor-pointer rounded-md bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-muted-foreground hover:text-foreground"
                        },
                        onclick: move |_| handler.call(!follow_tail),
                        "{resolved_follow}"
                    }
                }
                if visible_len > 0 {
                    if let Some(jump_handler) = on_jump_to_bottom {
                        button {
                            r#type: "button",
                            aria_label: "{resolved_jump}",
                            title: "{resolved_jump}",
                            "data-vmux-jump-bottom": "",
                            class: "flex size-6 cursor-pointer items-center justify-center rounded-md bg-surface-subtle text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                            onclick: move |_| jump_handler.call(()),
                            LineIconView { icon: LineIcon::ArrowDown, class: "size-3.5".to_string() }
                        }
                    }
                }
                CopyButton { text: copy_all }
            }
        }
    };

    let empty = rsx! {
        div { class: "flex items-center justify-center px-4 py-10 text-ui-xs text-muted-foreground",
            "{resolved_empty}"
        }
    };

    rsx! {
        div {
            "data-vmux-stream-log-viewer": "",
            "data-vmux-log-visible": "{visible_len}",
            "data-vmux-log-total": "{total_len}",
            class: cn([
                "overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle",
                class.as_str(),
            ]),
            VirtualList {
                item_count: visible_len,
                item_height: row_height,
                viewport_height,
                overscan,
                scroll_to_index,
                scroll_align: VirtualScrollAlign::End,
                loading_more: streaming,
                skeleton_tail_count,
                role: "log".to_string(),
                item_role: "listitem".to_string(),
                header: Some(header),
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(&line_idx) = visible.get(vrow.index) else {
                        return rsx! {};
                    };
                    let Some(line) = lines.get(line_idx) else {
                        return rsx! {};
                    };
                    let segments = LogQuery::highlight_segments(&line.message, &search_query);
                    let copy_line = line.clone();
                    let copy_label = translate("common-copy");
                    rsx! {
                        div {
                            style: "height: {vrow.height}px;",
                            "data-vmux-log-line-id": "{line.id}",
                            class: "group flex items-center gap-2 border-b border-border-subtle px-3 text-[11px] leading-none hover:bg-surface-subtle",
                            span { class: "w-10 shrink-0 text-right tabular-nums text-muted-foreground/60 select-none", "{line.line_number}" }
                            if !line.timestamp.is_empty() {
                                span { class: "shrink-0 tabular-nums text-muted-foreground/75", "{line.timestamp}" }
                            }
                            span {
                                class: cn(["shrink-0 rounded px-1 py-0.5 text-[10px] font-semibold", line.level.badge_class()]),
                                "{line.level.badge_label()}"
                            }
                            if !line.source.is_empty() {
                                span { class: "shrink-0 rounded bg-surface-subtle px-1 py-0.5 text-[10px] text-muted-foreground", "{line.source}" }
                            }
                            span { class: "min-w-0 flex-1 truncate text-foreground",
                                for (seg_idx, segment) in segments.into_iter().enumerate() {
                                    if segment.matched {
                                        mark { key: "seg-{seg_idx}", class: "rounded-xs bg-warning-subtle px-0.5 text-warning", "{segment.text}" }
                                    } else {
                                        span { key: "seg-{seg_idx}", "{segment.text}" }
                                    }
                                }
                            }
                            button {
                                r#type: "button",
                                aria_label: "{copy_label}",
                                title: "{copy_label}",
                                "data-vmux-copy-line": "{line.id}",
                                class: "flex size-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-surface-hover hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100",
                                onclick: move |event: MouseEvent| {
                                    event.stop_propagation();
                                    Clipboard::write(&copy_line.to_string());
                                    if let Some(handler) = on_copy_line {
                                        handler.call(copy_line.clone());
                                    }
                                },
                                LineIconView { icon: LineIcon::Copy, class: "size-3".to_string() }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    fn sample_line(idx: usize, level: LogLevel, message: &str) -> StreamLogLine {
        StreamLogLine {
            id: idx as u64,
            line_number: idx + 1,
            timestamp: format!("12:00:{:02}", idx % 60),
            level,
            source: "worker".into(),
            message: message.into(),
        }
    }

    #[component]
    fn FilteredLogFixture(
        lines: Vec<StreamLogLine>,
        search_query: String,
        min_level: Option<LogLevel>,
        enabled_levels: Vec<LogLevel>,
    ) -> Element {
        rsx! {
            StreamLogViewer {
                lines,
                search_query,
                min_level,
                enabled_levels,
                follow_tail: false,
            }
        }
    }

    #[test]
    fn stream_log_filter_handles_explicit_levels_min_level_and_search() {
        let lines = vec![
            sample_line(0, LogLevel::Debug, "init cache"),
            sample_line(1, LogLevel::Info, "ready"),
            sample_line(2, LogLevel::Warn, "cache pressure"),
            sample_line(3, LogLevel::Error, "cache failure"),
        ];
        let mut by_pills = VirtualDom::new_with_props(
            FilteredLogFixture,
            FilteredLogFixtureProps {
                lines: lines.clone(),
                search_query: "cache".into(),
                min_level: None,
                enabled_levels: vec![LogLevel::Warn, LogLevel::Error],
            },
        );
        by_pills.rebuild_in_place();
        let html = dioxus_ssr::render(&by_pills);
        assert!(html.contains("data-vmux-log-visible=\"2\""), "{html}");
        assert!(html.contains("data-vmux-log-line-id=\"2\""), "{html}");
        assert!(html.contains("data-vmux-log-line-id=\"3\""), "{html}");
        assert!(!html.contains("data-vmux-log-line-id=\"0\""), "{html}");

        let mut by_min = VirtualDom::new_with_props(
            FilteredLogFixture,
            FilteredLogFixtureProps {
                lines,
                search_query: String::new(),
                min_level: Some(LogLevel::Warn),
                enabled_levels: Vec::new(),
            },
        );
        by_min.rebuild_in_place();
        let html = dioxus_ssr::render(&by_min);
        assert!(html.contains("data-vmux-log-visible=\"2\""), "{html}");
        assert!(html.contains("data-vmux-log-line-id=\"2\""), "{html}");
        assert!(html.contains("data-vmux-log-line-id=\"3\""), "{html}");
    }

    #[component]
    fn BoundedLogFixture() -> Element {
        let lines: Vec<StreamLogLine> = (0..2_000)
            .map(|idx| sample_line(idx, LogLevel::Info, &format!("event {idx} ready")))
            .collect();
        rsx! {
            StreamLogViewer {
                lines,
                search_query: "ready".to_string(),
                follow_tail: false,
                streaming: true,
                skeleton_tail_count: 2,
                row_height: 26.0,
                viewport_height: 260.0,
                overscan: 2,
                on_toggle_level: EventHandler::new(|_| {}),
                on_toggle_follow: EventHandler::new(|_| {}),
                on_jump_to_bottom: EventHandler::new(|_| {}),
            }
        }
    }

    #[test]
    fn stream_log_viewer_bounds_dom_rows_and_renders_roles_highlights_and_skeletons() {
        let mut dom = VirtualDom::new(BoundedLogFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"log\""), "{html}");
        assert!(html.contains("role=\"listitem\""), "{html}");
        assert!(html.contains("data-vmux-log-total=\"2000\""), "{html}");
        assert!(html.contains("<mark"), "{html}");
        assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
        assert!(html.contains("data-vmux-jump-bottom"), "{html}");
        let rendered_rows = html.matches("data-vmux-log-line-id=\"").count();
        assert!(
            rendered_rows > 0 && rendered_rows < 30,
            "expected bounded virtualized DOM rows, got {rendered_rows}"
        );
    }
}
