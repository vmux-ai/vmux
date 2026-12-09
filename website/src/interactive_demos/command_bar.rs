use dioxus::prelude::*;

use crate::i18n::t;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CommandBarMode {
    All,
    Url,
    Path,
}

#[derive(Clone, Copy)]
struct PaletteEntry {
    section: &'static str,
    title: &'static str,
    subtitle: &'static str,
    trailing: &'static str,
    mode: CommandBarMode,
}

const ENTRIES: &[PaletteEntry] = &[
    PaletteEntry {
        section: "PAGES",
        title: "Knowledge Notes",
        subtitle: "Local Markdown notes, embeds & Kanban",
        trailing: "vmux://knowledge/",
        mode: CommandBarMode::All,
    },
    PaletteEntry {
        section: "WORKFLOWS",
        title: "/note — Take note from page",
        subtitle: "browser_read_page · write_knowledge",
        trailing: "Workflow",
        mode: CommandBarMode::All,
    },
    PaletteEntry {
        section: "COMMANDS",
        title: "Split Pane Right",
        subtitle: "Open active target beside current pane",
        trailing: "⌘D",
        mode: CommandBarMode::All,
    },
    PaletteEntry {
        section: "COMMANDS",
        title: "Toggle Side Sheet",
        subtitle: "Show or hide Spaces, Bookmarks & Stacks",
        trailing: "⌘B",
        mode: CommandBarMode::All,
    },
    PaletteEntry {
        section: "SEARCH",
        title: "Search DuckDuckGo",
        subtitle: "Open live search results in current Chromium pane",
        trailing: "duckduckgo.com",
        mode: CommandBarMode::Url,
    },
    PaletteEntry {
        section: "SEARCH",
        title: "Search Google",
        subtitle: "Query Google directly from ⌘L address focus",
        trailing: "google.com",
        mode: CommandBarMode::Url,
    },
    PaletteEntry {
        section: "HISTORY",
        title: "Kyoto — Wikipedia",
        subtitle: "Visited in Personal Space",
        trailing: "en.wikipedia.org/wiki/Kyoto",
        mode: CommandBarMode::Url,
    },
    PaletteEntry {
        section: "INTERNAL",
        title: "Docker Containers (Linux VM)",
        subtitle: "Inspect Compose services & forwarded ports",
        trailing: "vmux://vm/docker/containers",
        mode: CommandBarMode::Url,
    },
    PaletteEntry {
        section: "FILES",
        title: "examples/apps/desktop/counter.rs",
        subtitle: "Rust · Desktop counter example",
        trailing: "Editor",
        mode: CommandBarMode::Path,
    },
    PaletteEntry {
        section: "FILES",
        title: "crates/sdk/vmux_dx/src/feature.ron",
        subtitle: "Declarative feature & workflow manifest",
        trailing: "Editor",
        mode: CommandBarMode::Path,
    },
    PaletteEntry {
        section: "DIRECTORIES",
        title: "website/content/features/",
        subtitle: "22 localized feature showcase MDX files",
        trailing: "Folder",
        mode: CommandBarMode::Path,
    },
    PaletteEntry {
        section: "FILES",
        title: "knowledge/projects/lisbon-weekend.md",
        subtitle: "Frontmatter note · #travel #lisbon",
        trailing: "Knowledge",
        mode: CommandBarMode::Path,
    },
];

#[component]
pub fn CommandBarDemo(initial_mode: CommandBarMode) -> Element {
    let mut mode = use_signal(move || initial_mode);
    let mut query = use_signal(move || match initial_mode {
        CommandBarMode::All => String::new(),
        CommandBarMode::Url => "Kyoto historic districts".to_string(),
        CommandBarMode::Path => "examples/".to_string(),
    });
    let mut selected_idx = use_signal(|| 0usize);
    let mut last_opened = use_signal(|| None::<String>);

    let active_mode = mode();
    let needle = query().trim().to_ascii_lowercase();
    let filtered: Vec<&PaletteEntry> = ENTRIES
        .iter()
        .filter(|entry| entry.mode == active_mode)
        .filter(|entry| {
            needle.is_empty()
                || active_mode == CommandBarMode::Url
                || entry.title.to_ascii_lowercase().contains(&needle)
                || entry.subtitle.to_ascii_lowercase().contains(&needle)
                || entry.trailing.to_ascii_lowercase().contains(&needle)
        })
        .collect();
    let safe_selected = selected_idx().min(filtered.len().saturating_sub(1));

    let prefix_badge = match active_mode {
        CommandBarMode::All => "⌘K",
        CommandBarMode::Url => "⌘L",
        CommandBarMode::Path => "⌘/",
    };

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center gap-1.5",
                for (m, label, default_q) in [
                    (CommandBarMode::All, "⌘K Commands & Pages", ""),
                    (CommandBarMode::Url, "⌘L URL & Search", "Kyoto historic districts"),
                    (CommandBarMode::Path, "⌘/ Local Path", "examples/"),
                ] {
                    button {
                        r#type: "button",
                        class: if active_mode == m {
                            "cursor-pointer rounded-full border border-border-strong bg-text px-2.5 py-1 font-mono text-[11px] font-medium text-bg"
                        } else {
                            "cursor-pointer rounded-full border border-border bg-surface px-2.5 py-1 font-mono text-[11px] text-text-muted hover:text-text"
                        },
                        onclick: move |_| {
                            mode.set(m);
                            query.set(default_q.to_string());
                            selected_idx.set(0);
                            last_opened.set(None);
                        },
                        "{label}"
                    }
                }
            }

            div { class: "mx-auto flex w-full max-w-xl flex-1 flex-col overflow-hidden rounded-2xl border border-border-strong bg-bg shadow-xl",
                div { class: "flex items-center gap-2 border-b border-border px-3.5 py-2.5",
                    kbd { class: "rounded border border-border bg-code-bg px-1.5 py-0.5 font-mono text-[10px] font-medium text-text-muted",
                        "{prefix_badge}"
                    }
                    input {
                        r#type: "text",
                        class: "min-w-0 flex-1 bg-transparent text-sm text-text placeholder:text-text-faint outline-none",
                        placeholder: "{t(\"demo-cmd-placeholder\")}",
                        value: "{query()}",
                        oninput: move |ev| {
                            query.set(ev.value());
                            selected_idx.set(0);
                        },
                    }
                    if !query().is_empty() {
                        button {
                            r#type: "button",
                            class: "cursor-pointer rounded px-1.5 py-0.5 font-mono text-[10px] text-text-faint hover:bg-surface hover:text-text",
                            onclick: move |_| query.set(String::new()),
                            "ESC"
                        }
                    }
                }

                div { class: "flex flex-1 flex-col gap-1 p-2",
                    for (idx, entry) in filtered.iter().enumerate() {
                        {
                            let is_sel = idx == safe_selected;
                            let prev_section = idx.checked_sub(1).and_then(|i| filtered.get(i)).map(|e| e.section);
                            let show_section = prev_section != Some(entry.section);
                            let opened_label = format!("{} ({})", entry.title, entry.trailing);
                            rsx! {
                                if show_section {
                                    div { class: "px-2.5 pb-0.5 pt-1.5 font-mono text-[10px] font-medium uppercase tracking-[0.08em] text-text-faint",
                                        "{entry.section}"
                                    }
                                }
                                button {
                                    r#type: "button",
                                    class: if is_sel {
                                        "flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg bg-surface px-3 py-2 text-left text-text transition-colors"
                                    } else {
                                        "flex w-full cursor-pointer items-center justify-between gap-3 rounded-lg px-3 py-2 text-left text-text-muted transition-colors hover:bg-surface/60 hover:text-text"
                                    },
                                    onmouseenter: move |_| selected_idx.set(idx),
                                    onclick: move |_| {
                                        selected_idx.set(idx);
                                        last_opened.set(Some(opened_label.clone()));
                                    },
                                    div { class: "min-w-0 flex-1",
                                        p { class: "truncate text-xs font-medium text-text", "{entry.title}" }
                                        p { class: "truncate text-[11px] text-text-muted", "{entry.subtitle}" }
                                    }
                                    span { class: "shrink-0 rounded bg-code-bg px-2 py-0.5 font-mono text-[10px] text-text-faint",
                                        "{entry.trailing}"
                                    }
                                }
                            }
                        }
                    }
                }

                if let Some(opened) = last_opened() {
                    div { class: "flex items-center justify-between gap-2 border-t border-border bg-surface/60 px-3.5 py-2 text-[11px] text-text-muted",
                        span { class: "truncate font-mono", "→ {opened}" }
                        button {
                            r#type: "button",
                            class: "shrink-0 cursor-pointer text-[10px] font-medium text-text underline",
                            onclick: move |_| last_opened.set(None),
                            "{t(\"demo-interactive-reset\")}"
                        }
                    }
                }
            }
        }
    }
}
