use dioxus::prelude::*;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

use crate::i18n::t;
use crate::mdx::render::InlineText;
use crate::sdk::CodeBlock;
use crate::site::SectionAnchorButton;

pub(super) use self::forms::{
    InputStorybookSection, NoticeStorybookSection, SwitchStorybookSection,
};
pub(super) use self::primitives::{BadgeStorybookSection, ButtonStorybookSection};

mod forms;
mod primitives;

#[derive(PartialEq)]
pub(super) struct PropRow {
    pub name: &'static str,
    pub ty: &'static str,
    pub default: &'static str,
    pub description: &'static str,
}

#[component]
pub(super) fn StorybookSection(
    slug: &'static str,
    category: &'static str,
    title: &'static str,
    description: &'static str,
    stage: Element,
    controls: Element,
    code: String,
    props_table: &'static [PropRow],
) -> Element {
    let mut tab = use_signal(|| "preview");

    rsx! {
        section { id: "{slug}", "data-ui-section": "{slug}", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "{category}" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "{title}" }
                        SectionAnchorButton { id: slug.to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: description.to_string() }
                    }
                }
                SegmentedControl {
                    active: tab().to_string(),
                    items: vec![
                        SegmentedControlItem {
                            id: "preview".into(),
                            label: "Preview".into(),
                            icon: None,
                        },
                        SegmentedControlItem {
                            id: "code".into(),
                            label: "Code".into(),
                            icon: None,
                        },
                        SegmentedControlItem {
                            id: "props".into(),
                            label: "Props".into(),
                            icon: None,
                        },
                    ],
                    onselect: move |next: String| {
                        tab.set(match next.as_str() {
                            "code" => "code",
                            "props" => "props",
                            _ => "preview",
                        });
                    },
                }
            }
            if tab() == "preview" {
                div { class: "mt-5 grid gap-4 lg:grid-cols-[minmax(0,1fr)_17.5rem]",
                    div { class: "flex min-h-48 flex-col items-center justify-center gap-5 rounded-2xl border border-border bg-background p-8",
                        {stage}
                    }
                    div { class: "flex flex-col gap-3 rounded-2xl border border-border bg-card p-4",
                        p { class: "font-mono text-[10px] uppercase tracking-wider text-muted-foreground", "Controls" }
                        {controls}
                    }
                }
            } else if tab() == "code" {
                div { class: "mt-5", "data-storybook-code": "{slug}",
                    CodeBlock {
                        lang: "rust".to_string(),
                        label: format!("vmux_ui · {title}"),
                        code,
                        toast: t("toast-code-copied").to_string(),
                    }
                }
            } else {
                div { class: "mt-5 overflow-x-auto rounded-xl border border-border bg-card",
                    table { class: "w-full border-collapse text-left text-xs",
                        thead { class: "border-b border-border bg-background/60 font-mono text-[10px] uppercase tracking-wider text-muted-foreground",
                            tr {
                                th { class: "px-4 py-2.5", "Prop" }
                                th { class: "px-4 py-2.5", "Type" }
                                th { class: "px-4 py-2.5", "Default" }
                                th { class: "px-4 py-2.5", "Description" }
                            }
                        }
                        tbody { class: "divide-y divide-border-subtle",
                            for row in props_table {
                                tr { key: "{row.name}",
                                    td { class: "px-4 py-2 font-mono font-medium text-foreground", "{row.name}" }
                                    td { class: "px-4 py-2 font-mono text-info", "{row.ty}" }
                                    td { class: "px-4 py-2 font-mono text-muted-foreground", "{row.default}" }
                                    td { class: "px-4 py-2 text-muted-foreground", "{row.description}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
