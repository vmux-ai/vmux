use dioxus::prelude::*;
use vmux_ui::components::manager::{ManagerButton, ManagerButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::state::{McpRegisterRequest, ToolOpenRequest};

#[component]
pub(super) fn McpRegistryCard(config_path: String) -> Element {
    let mut id = use_signal(String::new);
    let mut transport = use_signal(|| "http".to_string());
    let mut target = use_signal(String::new);
    let mut args = use_signal(String::new);
    let mut bearer_env = use_signal(String::new);
    let mut oauth = use_signal(|| false);
    let open_path = config_path.clone();
    let is_stdio = transport() == "stdio";
    let can_submit = !id().trim().is_empty() && !target().trim().is_empty();
    rsx! {
        div { class: "flex flex-col gap-3 rounded-2xl bg-foreground/[0.035] p-3 ring-1 ring-inset ring-foreground/10 sm:p-4",
            div { class: "flex flex-wrap items-center gap-3",
                div { class: "min-w-0 flex-1",
                    div { class: "font-medium text-foreground/95", {translate("tools-provider-mcp-servers")} }
                    div { class: "truncate font-mono text-xs text-muted-foreground/70", "{config_path}" }
                }
                ManagerButton {
                    variant: ManagerButtonVariant::Secondary,
                    disabled: config_path.is_empty(),
                    onclick: move |_| ToolOpenRequest::send_path(open_path.clone()),
                    {translate("common-open")}
                }
            }
            div { class: "grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-12",
                input {
                    class: "min-w-0 lg:col-span-3 rounded-lg bg-background px-2.5 py-1.5 text-xs text-foreground ring-1 ring-inset ring-foreground/12 focus:outline-none focus:ring-primary/50",
                    placeholder: "server-id",
                    value: "{id}",
                    oninput: move |event| id.set(event.value()),
                }
                select {
                    class: "min-w-0 lg:col-span-2 rounded-lg bg-background px-2 py-1.5 text-xs text-foreground ring-1 ring-inset ring-foreground/12 focus:outline-none focus:ring-primary/50",
                    value: "{transport}",
                    onchange: move |event| transport.set(event.value()),
                    option { value: "http", "http" }
                    option { value: "stdio", "stdio" }
                    option { value: "sse", "sse" }
                }
                input {
                    class: "min-w-0 sm:col-span-2 lg:col-span-4 rounded-lg bg-background px-2.5 py-1.5 text-xs text-foreground ring-1 ring-inset ring-foreground/12 focus:outline-none focus:ring-primary/50",
                    placeholder: if is_stdio { "npx" } else { "https://mcp.example.com/mcp" },
                    value: "{target}",
                    oninput: move |event| target.set(event.value()),
                }
                if is_stdio {
                    input {
                        class: "min-w-0 lg:col-span-2 rounded-lg bg-background px-2.5 py-1.5 text-xs text-foreground ring-1 ring-inset ring-foreground/12 focus:outline-none focus:ring-primary/50",
                        placeholder: "-y @scope/mcp",
                        value: "{args}",
                        oninput: move |event| args.set(event.value()),
                    }
                } else {
                    div { class: "min-w-0 lg:col-span-2 flex items-center gap-1.5",
                        input {
                            class: "min-w-0 flex-1 rounded-lg bg-background px-2 py-1.5 text-xs text-foreground ring-1 ring-inset ring-foreground/12 focus:outline-none focus:ring-primary/50 disabled:opacity-40",
                            placeholder: "TOKEN_ENV",
                            disabled: oauth(),
                            value: "{bearer_env}",
                            oninput: move |event| bearer_env.set(event.value()),
                        }
                        label { class: "flex shrink-0 cursor-pointer items-center gap-1 text-[10px] text-muted-foreground",
                            input {
                                r#type: "checkbox",
                                checked: oauth(),
                                onchange: move |event| oauth.set(event.checked()),
                            }
                            "OAuth"
                        }
                    }
                }
                div { class: "flex justify-end lg:col-span-1",
                    ManagerButton {
                        variant: ManagerButtonVariant::Primary,
                        disabled: !can_submit,
                        onclick: move |_| {
                            let _ = send(&McpRegisterRequest {
                                id: id(),
                                transport: transport(),
                                target: target(),
                                args: args(),
                                bearer_token_env_var: bearer_env(),
                                oauth: !is_stdio && oauth(),
                            });
                            id.set(String::new());
                            target.set(String::new());
                            args.set(String::new());
                            bearer_env.set(String::new());
                            oauth.set(false);
                        },
                        {translate("common-add")}
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn HomebrewSourceCard(root: String) -> Element {
    let brewfile = format!("{root}/Brewfile");
    let open_brewfile = brewfile.clone();
    rsx! {
        div { class: "flex flex-wrap items-center gap-3 rounded-2xl bg-foreground/[0.035] p-3 ring-1 ring-inset ring-foreground/10 sm:flex-nowrap sm:p-4",
            div { class: "grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-amber-500/10 text-amber-700 ring-1 ring-inset ring-amber-500/20 dark:text-amber-300",
                svg { class: "h-5 w-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                    path { d: "M17 11h1a4 4 0 0 1 0 8h-1" }
                    path { d: "M9 12v6" }
                    path { d: "M13 12v6" }
                    path { d: "M14 7.5c0-1.5-2.5-1.5-2.5 0 0-1.5-2.5-1.5-2.5 0 0-1.5-2.5-1.5-2.5 0" }
                    path { d: "M5 8h12v10a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2Z" }
                }
            }
            div { class: "min-w-0 flex-1",
                div { class: "font-medium text-foreground/95", {translate("tools-homebrew")} }
                div { class: "truncate text-xs text-muted-foreground/70", "{brewfile}" }
                div { class: "mt-1 text-[10px] text-muted-foreground/60",
                    {translate("tools-homebrew-sync")}
                }
            }
            ManagerButton {
                variant: ManagerButtonVariant::Secondary,
                disabled: root.is_empty(),
                onclick: move |_| ToolOpenRequest::send_path(open_brewfile.clone()),
                {translate("tools-open-brewfile")}
            }
        }
    }
}
