use std::collections::BTreeSet;

use dioxus::prelude::*;

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FocusZone {
    Address,
    Privacy,
    Bookmark,
    AgentToolbar,
}

#[derive(Clone, Copy)]
struct WorkflowPreset {
    id: &'static str,
    title: &'static str,
    slash: &'static str,
    description: &'static str,
    tools: &'static [&'static str],
}

const WORKFLOWS: &[WorkflowPreset] = &[
    WorkflowPreset {
        id: "note",
        title: "Take note from page",
        slash: "note",
        description: "Analyze the current web page with citations and save a structured Knowledge note.",
        tools: &["browser_read_page", "write_knowledge", "patch_knowledge"],
    },
    WorkflowPreset {
        id: "watch",
        title: "Watch price or availability",
        slash: "watch",
        description: "Track fares, hotel rates, or stock in a Knowledge note and re-check on schedule.",
        tools: &["browser_read_page", "browser_snapshot", "write_knowledge"],
    },
    WorkflowPreset {
        id: "transcript",
        title: "Extract timestamped transcript",
        slash: "transcript",
        description: "Capture lecture key points with clickable [MM:SS] jump links into Knowledge.",
        tools: &["browser_read_page", "write_knowledge"],
    },
];

const SEARCH_ENGINES: &[(&str, &str)] = &[
    ("DuckDuckGo", "https://duckduckgo.com/?q="),
    ("Google", "https://www.google.com/search?q="),
    ("Brave", "https://search.brave.com/search?q="),
];

#[component]
pub fn AddressBarDemo(open_agent_menu: bool) -> Element {
    let mut url_text = use_signal(|| "https://en.wikipedia.org/wiki/Kyoto".to_string());
    let mut editing_url = use_signal(|| false);
    let mut engine_idx = use_signal(|| 0usize);
    let mut privacy_masked = use_signal(|| false);
    let mut bookmarked = use_signal(|| true);
    let mut pinned = use_signal(|| false);
    let mut menu_open = use_signal(move || open_agent_menu);
    let mut selected_wf = use_signal(|| "note".to_string());
    let mut enabled_tools = use_signal(|| {
        ["browser_read_page", "write_knowledge"]
            .into_iter()
            .map(str::to_string)
            .collect::<BTreeSet<String>>()
    });
    let mut running_wf = use_signal(|| None::<String>);
    let mut focus_zone = use_signal(move || {
        if open_agent_menu {
            FocusZone::AgentToolbar
        } else {
            FocusZone::Address
        }
    });

    let active_zone = focus_zone();
    let ring_if = |zone: FocusZone| {
        if active_zone == zone {
            " ring-2 ring-text/30 bg-surface text-text"
        } else {
            ""
        }
    };
    let (engine_label, _) = SEARCH_ENGINES[engine_idx() % SEARCH_ENGINES.len()];
    let display_domain = url_text()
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
                        if editing_url() {
                            select {
                                class: "rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[10px] text-text-muted outline-none",
                                value: "{engine_idx()}",
                                onchange: move |ev| {
                                    if let Ok(idx) = ev.value().parse::<usize>() {
                                        engine_idx.set(idx);
                                    }
                                },
                                for (idx, (name, _)) in SEARCH_ENGINES.iter().enumerate() {
                                    option { value: "{idx}", "{name}" }
                                }
                            }
                            input {
                                r#type: "text",
                                class: "min-w-0 flex-1 bg-transparent font-mono text-xs text-text outline-none",
                                value: "{url_text()}",
                                oninput: move |ev| url_text.set(ev.value()),
                                onkeydown: move |ev| {
                                    if ev.key() == Key::Enter || ev.key() == Key::Escape {
                                        editing_url.set(false);
                                    }
                                },
                            }
                            button {
                                r#type: "button",
                                class: "rounded bg-text px-2 py-0.5 text-[10px] font-medium text-bg",
                                onclick: move |_| editing_url.set(false),
                                "Go"
                            }
                        } else {
                            button {
                                r#type: "button",
                                class: "flex min-w-0 flex-1 cursor-text items-center gap-2 text-left",
                                onclick: move |_| {
                                    focus_zone.set(FocusZone::Address);
                                    editing_url.set(true);
                                },
                                span { class: "inline-flex h-4 w-4 shrink-0 items-center justify-center rounded bg-surface font-serif text-[10px] font-semibold text-text",
                                    "W"
                                }
                                span { class: "truncate text-xs font-medium text-text",
                                    "{url_text()}"
                                }
                                kbd { class: "ml-auto hidden shrink-0 rounded border border-border bg-code-bg px-1 py-0.25 font-mono text-[9px] text-text-faint sm:inline",
                                    "⌘L"
                                }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if privacy_masked() { "true" } else { "false" },
                        class: format!(
                            "inline-flex h-7 shrink-0 cursor-pointer items-center gap-1 rounded-md px-2 text-[10px] font-medium transition-all{}{}",
                            if privacy_masked() {
                                " border border-border-strong bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Privacy)
                        ),
                        title: "Privacy Mask",
                        onclick: move |_| {
                            focus_zone.set(FocusZone::Privacy);
                            privacy_masked.set(!privacy_masked());
                        },
                        "🛡"
                        if privacy_masked() {
                            span { class: "hidden sm:inline", "Read-only" }
                        }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if bookmarked() { "true" } else { "false" },
                        class: format!(
                            "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if bookmarked() {
                                " text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Bookmark)
                        ),
                        title: "Bookmark (⌘D)",
                        onclick: move |_| {
                            focus_zone.set(FocusZone::Bookmark);
                            bookmarked.set(!bookmarked());
                        },
                        if bookmarked() { "★" } else { "☆" }
                    }
                    button {
                        r#type: "button",
                        aria_pressed: if pinned() { "true" } else { "false" },
                        class: format!(
                            "flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if pinned() {
                                " bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::Bookmark)
                        ),
                        title: "Pin to Side Sheet",
                        onclick: move |_| {
                            focus_zone.set(FocusZone::Bookmark);
                            pinned.set(!pinned());
                        },
                        "📌"
                    }
                    button {
                        r#type: "button",
                        aria_expanded: if menu_open() { "true" } else { "false" },
                        class: format!(
                            "relative flex h-7 w-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-xs transition-all{}{}",
                            if menu_open() || running_wf().is_some() {
                                " border border-border-strong bg-surface text-text"
                            } else {
                                " text-text-muted hover:bg-surface hover:text-text"
                            },
                            ring_if(FocusZone::AgentToolbar)
                        ),
                        title: "Agent Workflows",
                        onclick: move |_| {
                            focus_zone.set(FocusZone::AgentToolbar);
                            menu_open.set(!menu_open());
                        },
                        "✦"
                        if running_wf().is_some() {
                            span { class: "absolute right-1 top-1 h-1.5 w-1.5 rounded-full bg-emerald-500" }
                        }
                    }
                    span { class: "ml-0.5 hidden shrink-0 items-center gap-1.5 rounded-full border border-border bg-surface px-2 py-0.5 text-[11px] font-medium text-text sm:inline-flex",
                        span { class: "h-3.5 w-3.5 rounded-full bg-sky-500/80" }
                        "Gregor"
                    }
                }
            }

            if menu_open() {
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
                        if let Some(active_title) = running_wf() {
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
                                        onclick: move |_| running_wf.set(None),
                                        "{t(\"demo-interactive-reset\")}"
                                    }
                                }
                            }
                        }
                        div { class: "divide-y divide-border overflow-hidden rounded-lg border border-border bg-surface/40",
                            for wf in WORKFLOWS {
                                {
                                    let is_selected = selected_wf() == wf.id;
                                    let wf_id = wf.id;
                                    let wf_title = wf.title;
                                    let wf_tools = wf.tools;
                                    rsx! {
                                        div {
                                            key: "{wf.id}",
                                            class: if is_selected { "bg-surface p-2.5" } else { "p-2.5 hover:bg-surface/60" },
                                            div { class: "flex items-start justify-between gap-2",
                                                button {
                                                    r#type: "button",
                                                    class: "flex min-w-0 flex-1 cursor-pointer flex-col text-left",
                                                    onclick: move |_| {
                                                        selected_wf.set(wf_id.to_string());
                                                        enabled_tools.set(
                                                            wf_tools.iter().copied().map(str::to_string).collect(),
                                                        );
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
                                                        onclick: move |_| {
                                                            running_wf.set(Some(format!("/{} · {}", wf.slash, wf_title)));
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
                                                                let checked = enabled_tools.read().contains(*tool);
                                                                rsx! {
                                                                    label {
                                                                        key: "{tool}",
                                                                        class: "inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-border bg-bg px-2 py-0.5 font-mono text-[10px] text-text",
                                                                        input {
                                                                            r#type: "checkbox",
                                                                            checked,
                                                                            onchange: move |_| {
                                                                                let mut set = enabled_tools.write();
                                                                                if !set.remove(&tool_name) {
                                                                                    set.insert(tool_name.clone());
                                                                                }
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
                                                        onclick: move |_| {
                                                            running_wf.set(Some(format!("/{} · {}", wf.slash, wf_title)));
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
                                onclick: move |_| {
                                    focus_zone.set(zone);
                                    if zone == FocusZone::AgentToolbar {
                                        menu_open.set(true);
                                    } else if zone == FocusZone::Address {
                                        editing_url.set(true);
                                    }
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
                                    if privacy_masked() { "Privacy Mask: Active (Read-only for agents)" } else { "Privacy Mask: Off (Shared live context)" }
                                }
                                p { class: "mt-1", "Toggle the shield on sensitive tabs (banking, auth, mail) to block agent DOM reads and clicks in one click." }
                            },
                            FocusZone::Bookmark => rsx! {
                                p { class: "font-medium text-text",
                                    "Bookmark: "
                                    if bookmarked() { "Saved" } else { "Off" }
                                    " · Pin: "
                                    if pinned() { "Pinned to Side Sheet" } else { "Unpinned" }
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
