use crate::cn::cn;
use crate::components::toast::ToastTone;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusDotTone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

impl From<ToastTone> for StatusDotTone {
    fn from(value: ToastTone) -> Self {
        match value {
            ToastTone::Info => Self::Info,
            ToastTone::Success => Self::Success,
            ToastTone::Warning => Self::Warning,
            ToastTone::Error => Self::Error,
        }
    }
}

impl StatusDotTone {
    pub const fn dot_class(self) -> &'static str {
        match self {
            Self::Neutral => "bg-muted-foreground/70",
            Self::Info => "bg-info",
            Self::Success => "bg-success",
            Self::Warning => "bg-warning",
            Self::Error => "bg-destructive",
        }
    }

    pub const fn attr(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBarAlign {
    #[default]
    Leading,
    Center,
    Trailing,
}

impl StatusBarAlign {
    pub const fn class(self) -> &'static str {
        match self {
            Self::Leading => "justify-start",
            Self::Center => "flex-1 justify-center",
            Self::Trailing => "ms-auto justify-end",
        }
    }

    pub const fn attr(self) -> &'static str {
        match self {
            Self::Leading => "leading",
            Self::Center => "center",
            Self::Trailing => "trailing",
        }
    }
}

#[component]
pub fn StatusBar(
    #[props(default)] aria_label: String,
    #[props(default)] leading: Option<Element>,
    #[props(default)] center: Option<Element>,
    #[props(default)] trailing: Option<Element>,
    #[props(default)] class: String,
    #[props(default = rsx! {})] children: Element,
) -> Element {
    let resolved_label = if aria_label.is_empty() {
        translate("common-status")
    } else {
        aria_label
    };
    let has_slots = leading.is_some() || center.is_some() || trailing.is_some();

    rsx! {
        footer {
            role: "contentinfo",
            aria_label: "{resolved_label}",
            "data-vmux-status-bar": "",
            class: cn([
                "flex h-7 shrink-0 select-none items-center justify-between gap-2 border-t border-border-subtle bg-card/85 px-2.5 text-ui-xxs text-muted-foreground",
                class.as_str(),
            ]),
            if has_slots {
                StatusBarSection {
                    align: StatusBarAlign::Leading,
                    if let Some(slot) = leading {
                        {slot}
                    }
                }
                if let Some(slot) = center {
                    StatusBarSection {
                        align: StatusBarAlign::Center,
                        {slot}
                    }
                }
                StatusBarSection {
                    align: StatusBarAlign::Trailing,
                    if let Some(slot) = trailing {
                        {slot}
                    }
                }
            }
            {children}
        }
    }
}

#[component]
pub fn StatusBarSection(
    #[props(default)] align: StatusBarAlign,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        div {
            "data-vmux-status-section": align.attr(),
            class: cn([
                "flex min-w-0 items-center gap-1.5",
                align.class(),
                class.as_str(),
            ]),
            {children}
        }
    }
}

#[component]
pub fn StatusBarItem(
    label: String,
    #[props(default)] tone: Option<StatusDotTone>,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] tooltip: Option<String>,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    #[props(default)] on_click: Option<EventHandler<MouseEvent>>,
    #[props(default)] class: String,
) -> Element {
    let active_class = if active {
        "bg-surface-hover text-foreground"
    } else {
        "text-muted-foreground"
    };
    let tone_attr = tone.map(StatusDotTone::attr);

    if let Some(handler) = on_click {
        return rsx! {
            button {
                r#type: "button",
                disabled,
                title: tooltip.as_deref(),
                "data-vmux-status-item": "",
                "data-tone": tone_attr,
                "data-active": if active { "true" } else { "false" },
                class: cn([
                    "inline-flex h-5 max-w-full cursor-pointer items-center gap-1.5 rounded px-1.5 transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45",
                    active_class,
                    class.as_str(),
                ]),
                onclick: move |event| {
                    if !disabled {
                        handler.call(event);
                    }
                },
                StatusBarItemContent { label, tone, icon }
            }
        };
    }

    rsx! {
        span {
            title: tooltip.as_deref(),
            "data-vmux-status-item": "",
            "data-tone": tone_attr,
            "data-active": if active { "true" } else { "false" },
            class: cn([
                "inline-flex h-5 max-w-full items-center gap-1.5 rounded px-1.5",
                active_class,
                class.as_str(),
            ]),
            StatusBarItemContent { label, tone, icon }
        }
    }
}

#[component]
fn StatusBarItemContent(
    label: String,
    tone: Option<StatusDotTone>,
    icon: Option<LineIcon>,
) -> Element {
    rsx! {
        if let Some(dot) = tone {
            span {
                aria_hidden: "true",
                "data-vmux-status-dot": dot.attr(),
                class: cn(["size-1.5 shrink-0 rounded-full", dot.dot_class()]),
            }
        }
        if let Some(line_icon) = icon {
            LineIconView {
                icon: line_icon,
                class: "size-3 shrink-0".to_string(),
            }
        }
        span { class: "truncate", "{label}" }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[component]
    fn StatusBarFixture() -> Element {
        let mut clicks = use_signal(|| 0usize);
        rsx! {
            StatusBar {
                leading: rsx! {
                    StatusBarItem {
                        label: "main".to_string(),
                        tone: Some(StatusDotTone::Success),
                        icon: Some(LineIcon::GitBranch),
                        tooltip: Some("Current branch".to_string()),
                        on_click: move |_| clicks.set(clicks() + 1),
                    }
                },
                center: rsx! {
                    StatusBarItem {
                        label: "NORMAL".to_string(),
                        active: true,
                    }
                },
                trailing: rsx! {
                    StatusBarItem {
                        label: "Ln 42, Col 8".to_string(),
                        tone: Some(StatusDotTone::Warning),
                    }
                },
            }
            div { "clicks={clicks}" }
        }
    }

    #[test]
    fn status_bar_renders_sections_dots_tooltips_and_handles_clicks() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(StatusBarFixture);
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-status-bar"), "{html}");
        assert!(
            html.contains("data-vmux-status-section=\"leading\""),
            "{html}"
        );
        assert!(
            html.contains("data-vmux-status-section=\"center\""),
            "{html}"
        );
        assert!(
            html.contains("data-vmux-status-section=\"trailing\""),
            "{html}"
        );
        assert!(html.contains("data-vmux-status-dot=\"success\""), "{html}");
        assert!(html.contains("data-vmux-status-dot=\"warning\""), "{html}");
        assert!(html.contains("title=\"Current branch\""), "{html}");
        assert!(html.contains("main"), "{html}");
        assert!(html.contains("NORMAL"), "{html}");
        assert!(html.contains("Ln 42, Col 8"), "{html}");

        let click_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "click" => Some(*id),
                _ => None,
            })
            .expect("status bar item click listener");
        let click = Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        );
        dom.runtime().handle_event("click", click, click_id);
        dom.render_immediate_to_vec();
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains("clicks=1"), "{updated}");
    }
}
