use dioxus::prelude::*;
use vmux_api::command_bar::{CommandPaletteAgent, ProviderHealth};

use crate::cn::cn;
use crate::components::avatar::AgentThumbnail;
use crate::components::prompt_box::{PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

#[component]
pub fn AgentMenu(
    #[props(default)] placement: PromptPopupPlacement,
    options: Vec<CommandPaletteAgent>,
    selected_url: String,
    #[props(default)] offline_only: bool,
    #[props(default)] cursor: usize,
    #[props(default)] on_hover: Option<EventHandler<usize>>,
    on_select: EventHandler<String>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
) -> Element {
    rsx! {
        PromptPopup {
            placement,
            heading: translate("composer-agent"),
            on_dismiss,
            id: "start-agent-selector",
            if offline_only {
                div { class: "flex items-center gap-1.5 border-b border-border-subtle px-3 py-1.5 text-[10px] text-muted-foreground",
                    LineIconView { icon: LineIcon::ShieldCheck, class: "size-3 shrink-0 text-foreground".to_string() }
                    span { class: "font-medium text-foreground", {translate("space-offline-badge")} }
                    span { class: "truncate", {translate("space-offline-local-only-note")} }
                }
            }
            div { class: "p-1.5",
                for (index , option) in options.into_iter().enumerate() {
                    AgentMenuRow {
                        key: "{option.url}",
                        current: option.url == selected_url,
                        at_cursor: index == cursor,
                        blocked: offline_only && !option.is_local,
                        option,
                        on_hover: move |()| {
                            if let Some(hover) = on_hover {
                                hover.call(index);
                            }
                        },
                        on_pick: move |url| on_select.call(url),
                    }
                }
            }
        }
    }
}

#[component]
fn AgentMenuRow(
    option: CommandPaletteAgent,
    current: bool,
    at_cursor: bool,
    blocked: bool,
    on_hover: EventHandler<()>,
    on_pick: EventHandler<String>,
) -> Element {
    let url = option.url.clone();
    let icon = option.icon.favicon_url().to_string();
    let text = if blocked {
        "opacity-45 cursor-not-allowed text-muted-foreground"
    } else if current {
        "text-foreground"
    } else {
        "text-foreground-secondary hover:text-foreground"
    };
    let row_class = PromptMenuRow::class(at_cursor && !blocked);
    let health_dot = match option.health {
        ProviderHealth::Healthy => Some(("bg-success", translate("provider-health-online"))),
        ProviderHealth::Offline => Some((
            "bg-muted-foreground/40",
            translate("provider-health-offline"),
        )),
        ProviderHealth::Unknown => None,
    };
    rsx! {
        button {
            r#type: "button",
            disabled: blocked,
            class: cn([row_class.as_str(), text]),
            onmousedown: move |event| event.prevent_default(),
            onmouseenter: move |_| {
                if !blocked {
                    on_hover.call(());
                }
            },
            onclick: move |_| {
                if !blocked {
                    on_pick.call(url.clone());
                }
            },
            AgentThumbnail {
                src: (!icon.is_empty()).then_some(icon),
                seed: option.title.clone(),
                background: String::new(),
                alt: option.title.clone(),
                class: "h-5 w-5 text-[7px]",
            }
            div { class: "flex min-w-0 flex-1 flex-col text-left",
                div { class: "flex items-center gap-1.5",
                    span { class: "min-w-0 truncate", "{option.title}" }
                    if option.is_local {
                        span { class: "inline-flex shrink-0 items-center gap-1 rounded-full border border-border-subtle bg-surface-subtle px-1.5 py-0.25 text-[9px] font-medium text-muted-foreground",
                            if let Some((tone, label)) = health_dot {
                                span {
                                    class: cn(["size-1.5 rounded-full", tone]),
                                    title: label,
                                }
                            }
                            {translate("provider-local-badge")}
                        }
                    }
                }
                if !option.detail.is_empty() {
                    span { class: "truncate text-[10px] text-muted-foreground", "{option.detail}" }
                }
            }
            if blocked {
                LineIconView { icon: LineIcon::Shield, class: "h-3.5 w-3.5 shrink-0 text-muted-foreground".to_string() }
            } else if current {
                LineIconView { icon: LineIcon::Check, class: "h-3.5 w-3.5 shrink-0 text-success".to_string() }
            }
        }
    }
}
