use crate::cn::cn;
use crate::components::motion::Collapsible;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{HostBinding, HostEffect};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq)]
pub struct AccordionSection {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub disabled: bool,
    pub content: Element,
}

#[component]
pub fn Accordion(
    items: Vec<AccordionSection>,
    expanded_ids: Vec<String>,
    on_toggle: EventHandler<String>,
    #[props(default)] id_prefix: String,
    #[props(default)] class: String,
) -> Element {
    let prefix = if id_prefix.is_empty() {
        "vmux-accordion"
    } else {
        id_prefix.as_str()
    };
    let enabled_ids: Vec<String> = items
        .iter()
        .filter(|item| !item.disabled)
        .map(|item| item.id.clone())
        .collect();

    rsx! {
        div {
            "data-slot": "accordion",
            class: cn([
                "flex w-full flex-col divide-y divide-border-subtle overflow-hidden rounded-xl border border-border bg-card",
                class.as_str(),
            ]),
            for item in items {
                {
                    let is_open = expanded_ids.iter().any(|id| id == &item.id);
                    let trigger_id = format!("{prefix}-trigger-{}", item.id);
                    let panel_id = format!("{prefix}-panel-{}", item.id);
                    let click_id = item.id.clone();
                    let key_id = item.id.clone();
                    let nav_ids = enabled_ids.clone();
                    let nav_prefix = prefix.to_string();
                    let disabled = item.disabled;
                    let chevron_class = if is_open {
                        "size-4 shrink-0 text-muted-foreground rotate-180 transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
                    } else {
                        "size-4 shrink-0 text-muted-foreground transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
                    };
                    rsx! {
                        div {
                            key: "acc-{item.id}",
                            "data-slot": "accordion-item",
                            "data-state": if is_open { "open" } else { "closed" },
                            "data-disabled": disabled.then_some("true"),
                            class: "min-w-0",
                            h3 { class: "m-0 flex",
                                button {
                                    id: "{trigger_id}",
                                    r#type: "button",
                                    disabled,
                                    aria_expanded: is_open,
                                    aria_controls: "{panel_id}",
                                    class: "flex w-full cursor-pointer items-center justify-between gap-3 px-4 py-3 text-start text-ui font-medium text-foreground transition-colors duration-150 hover:bg-surface-subtle focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:transition-none",
                                    onclick: move |_| {
                                        if !disabled {
                                            on_toggle.call(click_id.clone());
                                        }
                                    },
                                    onkeydown: move |event: KeyboardEvent| {
                                        if disabled || nav_ids.is_empty() {
                                            return;
                                        }
                                        let Some(pos) = nav_ids.iter().position(|id| id == &key_id) else {
                                            return;
                                        };
                                        let next_idx = match event.key() {
                                            Key::ArrowDown => Some((pos + 1) % nav_ids.len()),
                                            Key::ArrowUp => Some(if pos == 0 { nav_ids.len() - 1 } else { pos - 1 }),
                                            Key::Home => Some(0),
                                            Key::End => Some(nav_ids.len() - 1),
                                            _ => None,
                                        };
                                        if let Some(target_idx) = next_idx {
                                            event.prevent_default();
                                            let target =
                                                format!("{nav_prefix}-trigger-{}", nav_ids[target_idx]);
                                            HostBinding::emit_effect(HostEffect::Focus {
                                                element: target,
                                            });
                                        }
                                    },
                                    div { class: "min-w-0 flex-1",
                                        div { class: "truncate", "{item.title}" }
                                        if let Some(subtitle) = &item.subtitle {
                                            div { class: "mt-0.5 truncate text-ui-xs font-normal text-muted-foreground", "{subtitle}" }
                                        }
                                    }
                                    LineIconView {
                                        icon: LineIcon::ChevronDown,
                                        class: chevron_class.to_string(),
                                    }
                                }
                            }
                            div {
                                id: "{panel_id}",
                                role: "region",
                                aria_labelledby: "{trigger_id}",
                                "data-state": if is_open { "open" } else { "closed" },
                                Collapsible {
                                    expanded: is_open,
                                    content_class: "px-4 pb-3.5 text-ui-sm leading-relaxed text-muted-foreground".to_string(),
                                    {item.content}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn AccordionDemo() -> Element {
        rsx! {
            Accordion {
                id_prefix: "faq".to_string(),
                expanded_ids: vec!["one".to_string()],
                on_toggle: move |_| {},
                items: vec![
                    AccordionSection {
                        id: "one".into(),
                        title: "First item".into(),
                        subtitle: Some("Details".into()),
                        disabled: false,
                        content: rsx! { "First answer" },
                    },
                    AccordionSection {
                        id: "two".into(),
                        title: "Second item".into(),
                        subtitle: None,
                        disabled: true,
                        content: rsx! { "Second answer" },
                    },
                ],
            }
        }
    }

    #[test]
    fn accordion_wires_aria_controls_labelledby_and_expanded_states() {
        let mut dom = VirtualDom::new(AccordionDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("aria-expanded=true"), "{html}");
        assert!(html.contains("aria-expanded=false"), "{html}");
        assert!(html.contains("aria-controls=\"faq-panel-one\""), "{html}");
        assert!(
            html.contains("aria-labelledby=\"faq-trigger-one\""),
            "{html}"
        );
        assert!(html.contains("role=\"region\""), "{html}");
    }
}
