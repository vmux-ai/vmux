use dioxus::prelude::*;

use crate::cn::cn;
use crate::components::tag::{Tag, TagTone};
use crate::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

#[component]
pub fn PropertySection(
    title: String,
    #[props(default)] subtitle: Option<String>,
    #[props(default)] count: Option<usize>,
    #[props(default = rsx! {})] actions: Element,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let section_class = cn(["space-y-2", class.as_str()]);
    rsx! {
        section { class: "{section_class}", "data-slot": "property-section",
            div { class: "flex items-end justify-between gap-3 px-1",
                div { class: "min-w-0",
                    div { class: "flex items-center gap-2",
                        h3 { class: "truncate text-xs font-semibold tracking-tight text-foreground",
                            "{title}"
                        }
                        if let Some(count) = count {
                            span { class: "font-mono text-[10px] tabular-nums text-muted-foreground/75",
                                "{count}"
                            }
                        }
                    }
                    if let Some(subtitle) = subtitle.filter(|s| !s.is_empty()) {
                        p { class: "mt-0.5 text-[11px] text-muted-foreground", "{subtitle}" }
                    }
                }
                div { class: "flex shrink-0 items-center gap-1.5", {actions} }
            }
            div { class: "divide-y divide-border-subtle overflow-hidden rounded-xl border border-border-subtle bg-card shadow-xs",
                {children}
            }
        }
    }
}

#[component]
pub fn PropertyRow(
    label: String,
    #[props(default)] hint: Option<String>,
    #[props(default)] type_badge: Option<String>,
    #[props(default)] stacked: bool,
    #[props(default = rsx! {})] trailing: Element,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let row_class = cn([
        if stacked {
            "group flex flex-col gap-2 px-4 py-3 transition-colors hover:bg-surface-subtle"
        } else {
            "group flex flex-col gap-2 px-4 py-2.5 transition-colors hover:bg-surface-subtle sm:flex-row sm:items-center sm:gap-4"
        },
        class.as_str(),
    ]);
    let label_col = if stacked {
        "flex items-center justify-between gap-2"
    } else {
        "flex min-w-0 shrink-0 flex-col sm:w-44"
    };
    let control_col = if stacked {
        "min-w-0 w-full"
    } else {
        "flex min-w-0 flex-1 items-center justify-end gap-2"
    };
    rsx! {
        div { class: "{row_class}", "data-slot": "property-row",
            div { class: "{label_col}",
                div { class: "flex min-w-0 items-center gap-1.5",
                    span { class: "truncate text-xs font-medium text-foreground", "{label}" }
                    if let Some(badge) = type_badge.filter(|b| !b.is_empty()) {
                        span { class: "shrink-0 rounded bg-muted px-1.5 py-px font-mono text-[9px] uppercase tracking-wide text-muted-foreground",
                            "{badge}"
                        }
                    }
                }
                if let Some(hint) = hint.filter(|h| !h.is_empty()) {
                    span { class: "mt-0.5 truncate text-[11px] text-muted-foreground", "{hint}" }
                }
            }
            div { class: "{control_col}",
                {children}
                {trailing}
            }
        }
    }
}

#[component]
pub fn TagListEditor(
    items: Vec<String>,
    #[props(default)] draft: Option<String>,
    #[props(default)] prefix: String,
    #[props(default)] placeholder: String,
    #[props(default)] class: String,
    #[props(default)] on_draft_change: Option<EventHandler<String>>,
    on_add: EventHandler<String>,
    on_remove: EventHandler<usize>,
) -> Element {
    let ime = use_ime_guard();
    let mut local_draft = use_signal(String::new);
    let controlled = draft.is_some();
    let current_draft = match draft {
        Some(value) => value,
        None => local_draft(),
    };
    let container_class = cn(["flex flex-wrap items-center gap-1.5", class.as_str()]);
    let submit_draft = current_draft.clone();
    rsx! {
        div { class: "{container_class}", "data-slot": "tag-list-editor",
            for (index, item) in items.iter().enumerate() {
                Tag {
                    key: "{index}:{item}",
                    label: format!("{prefix}{item}"),
                    tone: TagTone::Neutral,
                    on_remove: move |_| on_remove.call(index),
                }
            }
            input {
                r#type: "text",
                value: "{current_draft}",
                placeholder: "{placeholder}",
                class: "h-6 min-w-24 flex-1 rounded-md border border-transparent bg-transparent px-1.5 text-xs text-foreground outline-none placeholder:text-muted-foreground/60 focus:border-control-border focus:bg-control-bg",
                oncompositionstart: move |_| {
                    let _ = ImeComposition::from((ime, true));
                },
                oncompositionend: move |_| {
                    let _ = ImeComposition::from((ime, false));
                },
                oninput: move |event: FormEvent| {
                    let next = event.value();
                    if !controlled {
                        local_draft.set(next.clone());
                    }
                    if let Some(cb) = on_draft_change.as_ref() {
                        cb.call(next);
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    if ImeKeyHandled::from((ime, &event)).0 {
                        return;
                    }
                    if event.key() != Key::Enter {
                        return;
                    }
                    event.prevent_default();
                    let cleaned = submit_draft.trim().trim_start_matches('#').to_string();
                    if cleaned.is_empty() {
                        return;
                    }
                    if !controlled {
                        local_draft.set(String::new());
                    }
                    on_add.call(cleaned);
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_section_and_tag_list_editor_render_clean_structure() {
        let mut dom = VirtualDom::new(|| {
            rsx! {
                PropertySection {
                    title: "General".to_string(),
                    count: Some(2),
                    PropertyRow {
                        label: "Enabled".to_string(),
                        type_badge: Some("bool".to_string()),
                        span { "on" }
                    }
                    PropertyRow {
                        label: "Keywords".to_string(),
                        TagListEditor {
                            items: vec!["ecs".into(), "rust".into()],
                            placeholder: "Add keyword...".to_string(),
                            on_add: move |_| {},
                            on_remove: move |_| {},
                        }
                    }
                }
            }
        });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-slot=\"property-section\""));
        assert!(html.contains("data-slot=\"property-row\""));
        assert!(html.contains("data-slot=\"tag-list-editor\""));
        assert!(html.contains("ecs") && html.contains("rust"));
    }
}
