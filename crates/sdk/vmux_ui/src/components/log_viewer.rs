use crate::cn::cn;
use crate::components::copy::CopyButton;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub const fn badge_label(self) -> &'static str {
        match self {
            Self::Trace => "TRC",
            Self::Debug => "DBG",
            Self::Info => "INF",
            Self::Warn => "WRN",
            Self::Error => "ERR",
        }
    }

    pub const fn badge_class(self) -> &'static str {
        match self {
            Self::Trace => "bg-muted text-muted-foreground",
            Self::Debug => "bg-surface-hover text-muted-foreground",
            Self::Info => "bg-primary-subtle text-primary",
            Self::Warn => "bg-warning-subtle text-warning",
            Self::Error => "bg-destructive-subtle text-destructive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub line: usize,
    pub timestamp: String,
    pub level: LogLevel,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextHighlight {
    pub text: String,
    pub matched: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogQuery {
    pub filter: String,
    pub min_level: Option<LogLevel>,
}

impl LogQuery {
    pub fn highlight_segments(text: &str, query: &str) -> Vec<TextHighlight> {
        if text.is_empty() {
            return Vec::new();
        }
        let needle = query.trim();
        if needle.is_empty() {
            return vec![TextHighlight {
                text: text.to_string(),
                matched: false,
            }];
        }
        let lower_needle = needle.to_lowercase();
        let needle_chars: Vec<char> = lower_needle.chars().collect();
        let source_chars: Vec<char> = text.chars().collect();
        let lower_chars: Vec<char> = source_chars
            .iter()
            .map(|ch| ch.to_lowercase().next().unwrap_or(*ch))
            .collect();
        if needle_chars.is_empty() || needle_chars.len() > lower_chars.len() {
            return vec![TextHighlight {
                text: text.to_string(),
                matched: false,
            }];
        }
        let mut segments = Vec::new();
        let mut cursor = 0usize;
        let mut pos = 0usize;
        while pos + needle_chars.len() <= lower_chars.len() {
            if lower_chars
                .get(pos..pos + needle_chars.len())
                .is_some_and(|slice| slice == needle_chars.as_slice())
            {
                if pos > cursor {
                    let prefix: String = source_chars
                        .get(cursor..pos)
                        .unwrap_or_default()
                        .iter()
                        .collect();
                    segments.push(TextHighlight {
                        text: prefix,
                        matched: false,
                    });
                }
                let hit: String = source_chars
                    .get(pos..pos + needle_chars.len())
                    .unwrap_or_default()
                    .iter()
                    .collect();
                segments.push(TextHighlight {
                    text: hit,
                    matched: true,
                });
                pos += needle_chars.len();
                cursor = pos;
            } else {
                pos += 1;
            }
        }
        if cursor < source_chars.len() {
            let tail: String = source_chars
                .get(cursor..)
                .unwrap_or_default()
                .iter()
                .collect();
            segments.push(TextHighlight {
                text: tail,
                matched: false,
            });
        }
        segments
    }
}

#[component]
pub fn LogViewer(
    entries: Vec<LogEntry>,
    #[props(default)] filter: String,
    #[props(default)] highlight: String,
    #[props(default)] min_level: Option<LogLevel>,
    #[props(default)] follow_tail: bool,
    #[props(default)] on_toggle_follow: Option<EventHandler<bool>>,
    #[props(default = 26.0)] row_height: f64,
    #[props(default = 320.0)] viewport_height: f64,
    #[props(default = 6)] overscan: usize,
    #[props(default)] class: String,
) -> Element {
    let needle = filter.trim().to_lowercase();
    let visible: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            if let Some(min) = min_level
                && entry.level < min
            {
                return false;
            }
            needle.is_empty() || entry.message.to_lowercase().contains(&needle)
        })
        .map(|(index, _)| index)
        .collect();
    let visible_len = visible.len();
    let total_len = entries.len();
    let highlight_query = if highlight.is_empty() {
        filter
    } else {
        highlight
    };
    let scroll_to_index = (follow_tail && visible_len > 0).then(|| visible_len - 1);
    let copy_text: String = visible
        .iter()
        .filter_map(|&idx| entries.get(idx))
        .map(|entry| {
            format!(
                "{} [{}] {}",
                entry.timestamp,
                entry.level.badge_label(),
                entry.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    let header = rsx! {
        div { class: "flex items-center justify-between border-b border-border-subtle bg-card/95 px-3 py-1.5 text-ui-xs text-muted-foreground backdrop-blur-xs",
            span { class: "font-mono", "{visible_len} / {total_len}" }
            div { class: "flex items-center gap-2",
                if let Some(handler) = on_toggle_follow {
                    button {
                        r#type: "button",
                        aria_pressed: follow_tail,
                        class: if follow_tail {
                            "cursor-pointer rounded-md bg-primary-subtle px-2 py-0.5 text-[11px] font-medium text-primary"
                        } else {
                            "cursor-pointer rounded-md bg-surface-subtle px-2 py-0.5 text-[11px] font-medium text-muted-foreground hover:text-foreground"
                        },
                        onclick: move |_| handler.call(!follow_tail),
                        {translate("log-viewer-follow")}
                    }
                }
                CopyButton { text: copy_text }
            }
        }
    };

    let empty = rsx! {
        div { class: "flex items-center justify-center px-4 py-10 text-ui-xs text-muted-foreground",
            {translate("log-viewer-empty")}
        }
    };

    rsx! {
        div {
            "data-vmux-log-viewer": "",
            "data-vmux-log-rows": "{visible_len}",
            class: cn(["overflow-hidden rounded-lg bg-card font-mono ring-1 ring-border-subtle", class.as_str()]),
            VirtualList {
                item_count: visible_len,
                item_height: row_height,
                viewport_height,
                overscan,
                scroll_to_index,
                scroll_align: crate::components::virtual_list::VirtualScrollAlign::End,
                header: Some(header),
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(&entry_idx) = visible.get(vrow.index) else {
                        return rsx! {};
                    };
                    let Some(entry) = entries.get(entry_idx) else {
                        return rsx! {};
                    };
                    let segments = LogQuery::highlight_segments(&entry.message, &highlight_query);
                    rsx! {
                        div {
                            style: "height: {vrow.height}px;",
                            class: "flex items-center gap-2 border-b border-border-subtle px-3 text-[11px] leading-none hover:bg-surface-subtle",
                            span { class: "w-10 shrink-0 text-right text-muted-foreground/60 select-none", "{entry.line}" }
                            if !entry.timestamp.is_empty() {
                                span { class: "shrink-0 text-muted-foreground/75", "{entry.timestamp}" }
                            }
                            span {
                                class: cn(["shrink-0 rounded px-1 py-0.5 text-[10px] font-semibold", entry.level.badge_class()]),
                                "{entry.level.badge_label()}"
                            }
                            span { class: "min-w-0 flex-1 truncate text-foreground",
                                for (seg_idx, segment) in segments.into_iter().enumerate() {
                                    if segment.matched {
                                        mark { key: "seg-{seg_idx}", class: "rounded-xs bg-warning/30 px-0.5 text-foreground", "{segment.text}" }
                                    } else {
                                        span { key: "seg-{seg_idx}", "{segment.text}" }
                                    }
                                }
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

    #[component]
    fn LogViewerFilterFixture() -> Element {
        let entries = vec![
            LogEntry {
                line: 1,
                timestamp: "10:00:01".into(),
                level: LogLevel::Debug,
                message: "boot sequence".into(),
            },
            LogEntry {
                line: 2,
                timestamp: "10:00:02".into(),
                level: LogLevel::Warn,
                message: "Cache miss on Query".into(),
            },
            LogEntry {
                line: 3,
                timestamp: "10:00:03".into(),
                level: LogLevel::Error,
                message: "Query timeout".into(),
            },
        ];
        rsx! {
            LogViewer {
                entries,
                filter: "query".to_string(),
                min_level: Some(LogLevel::Warn),
            }
        }
    }

    #[test]
    fn log_query_filters_by_level_and_highlights_matches_case_insensitively() {
        let mut dom = VirtualDom::new(LogViewerFilterFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-log-rows=\"2\""), "{html}");
        assert!(!html.contains("boot sequence"), "{html}");
        assert!(html.contains("<mark"), "{html}");

        let segments = LogQuery::highlight_segments("Cache miss on Query", "query");
        assert_eq!(
            segments,
            vec![
                TextHighlight {
                    text: "Cache miss on ".into(),
                    matched: false,
                },
                TextHighlight {
                    text: "Query".into(),
                    matched: true,
                },
            ]
        );
    }
}
