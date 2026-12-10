use dioxus::prelude::*;

use super::address_bar_ecs::{
    AddressBarUiEvent, AddressBarUiState, FocusZone, SEARCH_ENGINES, WORKFLOWS,
    project_address_bar, setup_address_bar,
};
use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

#[component]
pub fn AddressBarDemo(open_agent_menu: bool) -> Element {
    let host = use_ecs_host::<AddressBarUiState, AddressBarUiEvent>(
        move |world, schedule| setup_address_bar(open_agent_menu, world, schedule),
        project_address_bar,
    );
    let state = host.state();
    let active_zone = state.focus_zone;
    let ring_if = |zone: FocusZone| {
        if active_zone == zone {
            " ring-2 ring-text/30 bg-surface text-text"
        } else {
            ""
        }
    };
    let (engine_label, _) = SEARCH_ENGINES[state.engine_idx % SEARCH_ENGINES.len()];
    let display_domain = state
        .url_text
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("en.wikipedia.org")
        .to_string();

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "rounded-xl border border-border bg-surface/60 p-2",
                div { class: "flex items-center gap-1 rounded-lg border border-border bg-bg px-2 py-1.5",
                    button {
                        r#type: "button",
                        class: "flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-text-muted hover:bg-surface hover:text-text",
                        aria_label: "Back",
                        "←"
                    }
                    button {
                        r#type: "button",
                        class: "flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-text-faint",
                        aria_label: "Forward",
                        "→"
                    }
                    button {
                        r#type: "button",
                        class: "flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-text-muted hover:bg-surface hover:text-text",
                        aria_label: "Reload",
                        "↻"
                    }
                    div {
                        class: format!(
                            "relative flex min-w-0 flex-1 items-center gap-2 rounded-md px-2 py-1 transition-all{}",
                            ring_if(FocusZone::Address)
                        ),
                        if state.editing_url {
                            select {
                                class: "rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[10px] text-text-muted outline-none",
                                value: "{state.engine_idx}",
                                onchange: {
                                    let host = host.clone();
                                    move |ev| {
                                        if let Ok(idx) = ev.value().parse::<usize>() {
                                            host.send(AddressBarUiEvent::SelectEngine(idx));
                                        }
                                    }
                                },
                                for (idx, (name, _)) in SEARCH_ENGINES.iter().enumerate() {
                                    option { value: "{idx}", "{name}" }
                                }
                            }
                            input {
                                r#type: "text",
                                class: "min-w-0 flex-1 bg-transparent font-mono text-xs text-text outline-none",
                                value: "{state.url_text}",
                                oninput: {
                                    let host = host.clone();
                                    move |ev| host.send(AddressBarUiEvent::SetUrl(ev.value()))
                                },
                                onkeydown: {
                                    let host = host.clone();
                                    move |ev| {
                                        if ev.key() == Key::Enter || ev.key() == Key::Escape {
                                            host.send(AddressBarUiEvent::SetEditing(false));
                                        }
                                    }
                                },
                            }
                            button {
                                r#type: "button",
                                class: "rounded bg-text px-2 py-0.5 text-[10px] font-medium text-bg",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(AddressBarUiEvent::SetEditing(false))
                                },
                                "Go"
                            }
                        } else {
                            button {
                                r#type: "button",
                                class: "flex min-w-0 flex-1 cursor-text items-center gap-2 text-left",
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(AddressBarUiEvent::SetEditing(true))
                                },
                                span { class: "inline-flex h-4 w-4 shrink-0 items-center justify-center rounded bg-surface font-serif text-[10px] font-semibold text-text",
                                    "W"
                                }
                                span { class: "truncate text-xs font-medium text-text",
                                    "{state.url_text}"
                                }
                                kbd { class: "ml-auto hidden shrink-0 rounded border border-border bg-code-bg px-1 py-0.25 font-mono text-[9px] text-text-faint sm:inline",
                                    "⌘L"
                                }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if state.privacy_masked { "true" } else { "false" },
                        class: format!(
                            "inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-md px-2 text-[10px] font-medium transition-all{}{}",
                            if state.privacy_masked {
                                " border border-border-strong bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Privacy)
                        ),
                        title: "Privacy Mask",
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(AddressBarUiEvent::TogglePrivacy)
                        },
                        "🛡"
                        if state.privacy_masked {
                            span { class: "hidden sm:inline", "Read-only" }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if state.bookmarked { "true" } else { "false" },
                        class: format!(
                            "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if state.bookmarked {
                                " text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Bookmark)
                        ),
                        title: "Bookmark (⌘D)",
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(AddressBarUiEvent::ToggleBookmark)
                        },
                        if state.bookmarked { "★" } else { "☆" }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if state.pinned { "true" } else { "false" },
                        class: format!(
                            "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if state.pinned {
                                " bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Bookmark)
                        ),
                        title: "Pin to Side Sheet",
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(AddressBarUiEvent::TogglePin)
                        },
                        "📌"
                    }
                    button {
                        r#type: "button",
                        aria_expanded: if state.menu_open { "true" } else { "false" },
                        class: format!(
                            "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if state.menu_open || state.running_wf.is_some() {
                                " border border-border-strong bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::AgentToolbar)
                        ),
                        title: "Agent Workflows",
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(AddressBarUiEvent::ToggleMenu)
                        },
                        "✦"
                        if state.running_wf.is_some() {
                            span { class: "absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-emerald-500" }
                        }
                    }
                    span { class: "ml-0.5 hidden shrink-0 items-center gap-1.5 rounded-full border border-border bg-surface px-2 py-0.5 text-[11px] font-medium text-text sm:inline-flex",
                        span { class: "h-3.5 w-3.5 rounded-full bg-sky-500/80" }
                        "Gregor"
                    }
                }
            }

            if state.menu_open {
                div { class: "ml-auto w-full max-w-md overflow-hidden rounded-xl border border-border-strong bg-bg shadow-lg",
                    div { class: "flex items-center justify-between gap-2 border-b border-border px-3.5 py-2.5",
                        div { class: "flex items-center gap-1.5 text-xs font-semibold text-text",
                            span { "✦" }
                            span { "Agent Workflows" }
                        }
                        span { class: "truncate rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[10px] text-text-muted",
                            "{display_domain}"
                        }
                    }
                    div { class: "flex flex-col gap-2 p-2.5",
                        if let Some(active_title) = state.running_wf.clone() {
                            div { class: "rounded-lg border border-border-strong bg-surface p-2.5 text-xs",
                                div { class: "flex items-center justify-between gap-2",
                                    span { class: "font-medium text-text", "{active_title}" }
                                    span { class: "inline-flex items-center gap-1 font-mono text-[10px] text-emerald-600 dark:text-emerald-400",
                                        span { class: "h-1.5 w-1.5 rounded-full bg-emerald-500" }
                                        "Running"
                                    }
                                }
                                div { class: "mt-2 flex items-center gap-2",
                                    span { class: "inline-flex h-7 flex-1 items-center justify-center rounded-md bg-text px-2.5 text-[11px] font-medium text-bg",
                                        "Open session"
                                    }
                                    button {
                                        r#type: "button",
                                        class: "inline-flex h-7 cursor-pointer items-center justify-center rounded-md border border-border bg-bg px-2.5 text-[11px] text-text-muted hover:text-text",
                                        onclick: {
                                            let host = host.clone();
                                            move |_| host.send(AddressBarUiEvent::ResetRun)
                                        },
                                        "{t(\"demo-interactive-reset\")}"
                                    }
                                }
                            }
                        }
                        div { class: "divide-y divide-border overflow-hidden rounded-lg border border-border bg-surface/40",
                            for wf in WORKFLOWS {
                                {
                                    let is_selected = state.selected_wf == wf.id;
                                    let wf_id = wf.id;
                                    let wf_title = wf.title;
                                    let wf_tools = wf.tools;
                                    let run_label = format!("/{} · {}", wf.slash, wf_title);
                                    rsx! {
                                        div {
                                            key: "{wf.id}",
                                            class: if is_selected { "bg-surface p-2.5" } else { "p-2.5 hover:bg-surface/60" },
                                            div { class: "flex items-start justify-between gap-2",
                                                button {
                                                    r#type: "button",
                                                    class: "flex min-w-0 flex-1 cursor-pointer flex-col text-left",
                                                    onclick: {
                                                        let host = host.clone();
                                                        move |_| host.send(AddressBarUiEvent::SelectWorkflow(wf_id, wf_tools))
                                                    },
                                                    div { class: "flex items-center gap-1.5",
                                                        span { class: "text-xs font-medium text-text", "{wf.title}" }
                                                        span { class: "rounded border border-border bg-bg px-1 py-px font-mono text-[9px] text-text-muted",
                                                            "/{wf.slash}"
                                                        }
                                                    }
                                                    p { class: "mt-0.5 text-[11px] leading-snug text-text-muted",
                                                        "{wf.description}"
                                                    }
                                                }
                                                if !is_selected {
                                                    button {
                                                        r#type: "button",
                                                        class: "mt-0.5 inline-flex h-6 shrink-0 cursor-pointer items-center gap-1 rounded-md border border-border bg-bg px-2 text-[10px] font-medium text-text hover:bg-surface",
                                                        onclick: {
                                                            let host = host.clone();
                                                            let label = run_label.clone();
                                                            move |_| host.send(AddressBarUiEvent::RunWorkflow(label.clone()))
                                                        },
                                                        "▶ {t(\"demo-toolbar-run\")}"
                                                    }
                                                }
                                            }
                                            if is_selected {
                                                div { class: "mt-2 flex flex-col gap-2 border-t border-border pt-2",
                                                    div { class: "flex flex-wrap gap-1.5",
                                                        for tool in wf.tools {
                                                            {
                                                                let tool_name = (*tool).to_string();
                                                                let checked = state.enabled_tools.contains(*tool);
                                                                rsx! {
                                                                    label {
                                                                        key: "{tool}",
                                                                        class: "inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border bg-bg px-2 py-0.5 font-mono text-[10px] text-text",
                                                                        input {
                                                                            r#type: "checkbox",
                                                                            checked,
                                                                            onchange: {
                                                                                let host = host.clone();
                                                                                let name = tool_name.clone();
                                                                                move |_| host.send(AddressBarUiEvent::ToggleTool(name.clone()))
                                                                            },
                                                                        }
                                                                        "{tool}"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    button {
                                                        r#type: "button",
                                                        class: "inline-flex h-7 w-full cursor-pointer items-center justify-center gap-1.5 rounded-md bg-text px-3 text-[11px] font-medium text-bg hover:opacity-90",
                                                        onclick: {
                                                            let host = host.clone();
                                                            let label = run_label.clone();
                                                            move |_| host.send(AddressBarUiEvent::RunWorkflow(label.clone()))
                                                        },
                                                        "▶ {t(\"demo-toolbar-run\")}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                div { class: "flex flex-1 flex-col justify-between gap-3 rounded-xl border border-border bg-surface/40 p-4",
                    div { class: "flex flex-wrap gap-1.5",
                        for (zone, label) in [
                            (FocusZone::Address, "Address & Search (⌘L)"),
                            (FocusZone::Privacy, "Privacy Mask"),
                            (FocusZone::Bookmark, "Bookmark & Pin"),
                            (FocusZone::AgentToolbar, "Agent Toolbar (✦)"),
                        ] {
                            button {
                                r#type: "button",
                                class: if active_zone == zone {
                                    "cursor-pointer rounded-full border border-border-strong bg-text px-2.5 py-1 text-[11px] font-medium text-bg"
                                } else {
                                    "cursor-pointer rounded-full border border-border bg-bg px-2.5 py-1 text-[11px] font-medium text-text-muted hover:text-text"
                                },
                                onclick: {
                                    let host = host.clone();
                                    move |_| host.send(AddressBarUiEvent::SelectZone(zone))
                                },
                                "{label}"
                            }
                        }
                    }
                    div { class: "rounded-lg border border-border bg-bg p-3 text-xs leading-relaxed text-text-muted",
                        match active_zone {
                            FocusZone::Address => rsx! {
                                p { class: "font-medium text-text", "Address Bar · Search Engine: {engine_label}" }
                                p { class: "mt-1", "Click the URL above or press ⌘L to edit routes, enter search queries, or switch between DuckDuckGo, Google, and Brave." }
                            },
                            FocusZone::Privacy => rsx! {
                                p { class: "font-medium text-text",
                                    if state.privacy_masked { "Privacy Mask: Active (Read-only for agents)" } else { "Privacy Mask: Off (Shared live context)" }
                                }
                                p { class: "mt-1", "Toggle the shield on sensitive tabs (banking, auth, mail) to block agent DOM reads and clicks in one click." }
                            },
                            FocusZone::Bookmark => rsx! {
                                p { class: "font-medium text-text",
                                    "Bookmark: "
                                    if state.bookmarked { "Saved" } else { "Off" }
                                    " · Pin: "
                                    if state.pinned { "Pinned to Side Sheet" } else { "Unpinned" }
                                }
                                p { class: "mt-1", "Bookmark any https:// or vmux:// page (⌘D) or pin it into the Side Sheet 5×3 quick-launch grid." }
                            },
                            FocusZone::AgentToolbar => rsx! {
                                p { class: "font-medium text-text", "Agent Toolbar (✦)" }
                                p { class: "mt-1", "Click ✦ on the address bar to launch scoped /note, /watch, or /transcript workflows with selectable MCP tool permissions." }
                            },
                        }
                    }
                }
            }
        }
    }
}
