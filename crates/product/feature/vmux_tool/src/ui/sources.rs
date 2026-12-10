use dioxus::prelude::*;
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::manager::{ManagerButton, ManagerButtonVariant};
use vmux_ui::components::select::{SelectField, SelectOptionItem, SelectSize};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::state::{McpDraftState, McpDraftUpdateRequest, McpRegisterRequest, ToolOpenRequest};

#[component]
pub(super) fn McpRegistryCard(config_path: String, draft: McpDraftState) -> Element {
    let open_path = config_path.clone();
    let display_path = config_path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty() && config_path.contains("/tmp/"))
        .map(str::to_string)
        .unwrap_or_else(|| config_path.clone());
    let transport = if draft.transport.is_empty() {
        "http".to_string()
    } else {
        draft.transport.clone()
    };
    let is_stdio = transport == "stdio";
    let can_submit = !draft.id.trim().is_empty() && !draft.target.trim().is_empty();
    let draft_for_id = draft.clone();
    let draft_for_transport = draft.clone();
    let draft_for_target = draft.clone();
    let draft_for_args = draft.clone();
    let draft_for_bearer = draft.clone();
    let draft_for_oauth = draft.clone();
    let draft_for_submit = draft.clone();
    let submit_transport = transport.clone();
    rsx! {
        div { class: "flex flex-col gap-3 rounded-2xl bg-foreground/[0.035] p-3 ring-1 ring-inset ring-foreground/10 sm:p-4",
            div { class: "flex flex-wrap items-center gap-3",
                div { class: "min-w-0 flex-1",
                    div { class: "font-medium text-foreground/95", {translate("tools-provider-mcp-servers")} }
                    div { class: "truncate font-mono text-xs text-muted-foreground/70", title: "{config_path}", "{display_path}" }
                }
                ManagerButton {
                    variant: ManagerButtonVariant::Secondary,
                    disabled: config_path.is_empty(),
                    onclick: move |_| ToolOpenRequest::send_path(open_path.clone()),
                    {translate("common-open")}
                }
            }
            div { class: "grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-12",
                div { class: "min-w-0 lg:col-span-2",
                    Input {
                        size: InputSize::Sm,
                        placeholder: "server-id",
                        value: "{draft.id}",
                        oninput: move |event: FormEvent| {
                            let mut next = draft_for_id.clone();
                            next.id = event.value();
                            let _ = send(&McpDraftUpdateRequest { draft: next });
                        },
                    }
                }
                div { class: "min-w-0 lg:col-span-2",
                    SelectField {
                        size: SelectSize::Sm,
                        value: Some(transport),
                        items: vec![
                            SelectOptionItem::new("http", "http"),
                            SelectOptionItem::new("stdio", "stdio"),
                            SelectOptionItem::new("sse", "sse"),
                        ],
                        onselect: move |value| {
                            let mut next = draft_for_transport.clone();
                            next.transport = value;
                            let _ = send(&McpDraftUpdateRequest { draft: next });
                        },
                    }
                }
                div { class: "min-w-0 sm:col-span-2 lg:col-span-4",
                    Input {
                        size: InputSize::Sm,
                        placeholder: if is_stdio { "npx" } else { "https://mcp.example.com/mcp" },
                        value: "{draft.target}",
                        oninput: move |event: FormEvent| {
                            let mut next = draft_for_target.clone();
                            next.target = event.value();
                            let _ = send(&McpDraftUpdateRequest { draft: next });
                        },
                    }
                }
                if is_stdio {
                    div { class: "min-w-0 lg:col-span-3",
                        Input {
                            size: InputSize::Sm,
                            placeholder: "-y @scope/mcp",
                            value: "{draft.args}",
                            oninput: move |event: FormEvent| {
                                let mut next = draft_for_args.clone();
                                next.args = event.value();
                                let _ = send(&McpDraftUpdateRequest { draft: next });
                            },
                        }
                    }
                } else {
                    div { class: "min-w-0 lg:col-span-3 flex items-center gap-2",
                        Input {
                            size: InputSize::Sm,
                            class: "min-w-0 flex-1",
                            placeholder: "TOKEN_ENV",
                            disabled: draft.oauth,
                            value: "{draft.bearer_token_env_var}",
                            oninput: move |event: FormEvent| {
                                let mut next = draft_for_bearer.clone();
                                next.bearer_token_env_var = event.value();
                                let _ = send(&McpDraftUpdateRequest { draft: next });
                            },
                        }
                        label { class: "flex shrink-0 cursor-pointer items-center gap-1.5 text-[11px] text-muted-foreground",
                            Checkbox {
                                checked: draft.oauth,
                                on_checked_change: move |checked| {
                                    let mut next = draft_for_oauth.clone();
                                    next.oauth = checked;
                                    let _ = send(&McpDraftUpdateRequest { draft: next });
                                },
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
                                id: draft_for_submit.id.clone(),
                                transport: submit_transport.clone(),
                                target: draft_for_submit.target.clone(),
                                args: draft_for_submit.args.clone(),
                                bearer_token_env_var: draft_for_submit.bearer_token_env_var.clone(),
                                oauth: !is_stdio && draft_for_submit.oauth,
                            });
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
            div { class: "grid h-10 w-10 shrink-0 place-items-center rounded-xl bg-warning/10 text-warning ring-1 ring-inset ring-warning/20",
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
