use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};
use vmux_ui::agent_icon::{AgentIcon, AgentIconVariant, ProviderIconView};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};

use crate::hooks::use_clipboard_copy;
use crate::site::SectionAnchorButton;

#[component]
pub(super) fn AgentLogosSection() -> Element {
    let mut filter = use_signal(String::new);
    let mut variant = use_signal(|| AgentIconVariant::Color);
    let toast = use_toast();
    let copy = use_clipboard_copy();
    let needle = filter().trim().to_ascii_lowercase();
    let matching: Vec<&'static str> = AgentIcon::VARIANT_NAMES
        .iter()
        .copied()
        .filter(|name| {
            needle.is_empty()
                || name.to_ascii_lowercase().contains(&needle)
                || name
                    .parse::<AgentIcon>()
                    .is_ok_and(|icon| icon.to_string().to_ascii_lowercase().contains(&needle))
        })
        .collect();
    let active_variant = variant();

    rsx! {
        section { id: "agent-logos", "data-ui-section": "agent-logos", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div {
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Icons" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "ACP Agent Logos" }
                        SectionAnchorButton { id: "agent-logos".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        crate::ui_catalog::InlineText { text: "Inline SVG brand logos for ACP agents and model providers via `vmux_ui::agent_icon::AgentIcon`. Toggle Color or Mono and click any logo to copy its enum variant.".to_string() }
                    }
                }
                div { class: "flex w-full max-w-md flex-wrap items-center justify-end gap-2",
                    div { class: "inline-flex rounded-lg border border-border bg-surface/60 p-0.5",
                        Button {
                            size: ButtonSize::Sm,
                            variant: if active_variant == AgentIconVariant::Color { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            onclick: move |_| variant.set(AgentIconVariant::Color),
                            "Color"
                        }
                        Button {
                            size: ButtonSize::Sm,
                            variant: if active_variant == AgentIconVariant::Mono { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            onclick: move |_| variant.set(AgentIconVariant::Mono),
                            "Mono"
                        }
                    }
                    div { class: "min-w-[12rem] flex-1",
                        Input {
                            size: InputSize::Sm,
                            value: filter(),
                            placeholder: "Search agent logos (e.g. claude, codex, mistral)...",
                            oninput: move |e: FormEvent| filter.set(e.value()),
                        }
                    }
                }
            }
            div { class: "mt-5 grid grid-cols-2 gap-2 sm:grid-cols-4 md:grid-cols-6",
                for name in matching {
                    if let Ok(icon) = name.parse::<AgentIcon>() {
                        button {
                            key: "{name}",
                            r#type: "button",
                            class: "flex flex-col items-center justify-center gap-2 rounded-xl border border-border bg-surface/60 px-2 py-3 text-text-muted transition-colors hover:border-border-strong hover:bg-surface hover:text-text",
                            onclick: move |_| {
                                let snippet = format!("AgentIcon::{name}");
                                copy(snippet.clone());
                                toast.success(
                                    format!("Copied {snippet}"),
                                    ToastOptions::new(),
                                );
                            },
                            ProviderIconView { icon, variant: active_variant, class: "size-6".to_string() }
                            span { class: "max-w-full truncate text-xs font-medium text-text", "{icon}" }
                            span { class: "max-w-full truncate font-mono text-[10px] text-text-faint", "{name}" }
                        }
                    }
                }
            }
        }
    }
}
