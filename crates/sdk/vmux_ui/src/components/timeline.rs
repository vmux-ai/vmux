use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineTone {
    #[default]
    Neutral,
    Primary,
    Success,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineEntry {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
    pub timestamp: String,
    pub tone: TimelineTone,
}

#[component]
pub fn Timeline(entries: Vec<TimelineEntry>, #[props(default)] class: String) -> Element {
    if entries.is_empty() {
        return rsx! {
            div { class: cn(["rounded-lg bg-card px-4 py-8 text-center text-ui-xs text-muted-foreground ring-1 ring-border-subtle", class.as_str()]),
                {translate("timeline-empty")}
            }
        };
    }
    rsx! {
        ol {
            "data-vmux-timeline": "",
            class: cn(["relative space-y-4 border-s border-border-subtle ps-5", class.as_str()]),
            for entry in entries {
                li {
                    key: "tl-{entry.id}",
                    class: "relative space-y-0.5 text-ui-xs",
                    span {
                        class: cn([
                            "absolute -start-[25px] top-1 size-2.5 rounded-full ring-4 ring-background",
                            match entry.tone {
                                TimelineTone::Neutral => "bg-muted-foreground/50",
                                TimelineTone::Primary => "bg-primary",
                                TimelineTone::Success => "bg-success",
                                TimelineTone::Warning => "bg-warning",
                                TimelineTone::Error => "bg-destructive",
                            },
                        ]),
                    }
                    div { class: "flex items-baseline justify-between gap-3",
                        p { class: "font-medium text-foreground", "{entry.title}" }
                        span { class: "shrink-0 font-mono text-[11px] text-muted-foreground", "{entry.timestamp}" }
                    }
                    if let Some(detail) = &entry.detail {
                        p { class: "text-muted-foreground", "{detail}" }
                    }
                }
            }
        }
    }
}
