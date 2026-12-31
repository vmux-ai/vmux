use crate::cn::cn;
use crate::components::virtual_list::{VirtualList, VirtualListRow};
use crate::i18n::translate;
use crate::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandPaletteItem {
    pub id: String,
    pub label: String,
    pub section: String,
    pub shortcut: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteNavigationIntent {
    Previous,
    Next,
    Confirm,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteMatch {
    pub text: String,
    pub matched: bool,
}

#[component]
pub fn CommandPalette(
    open: bool,
    query: String,
    items: Vec<CommandPaletteItem>,
    selected_index: usize,
    on_query_change: EventHandler<String>,
    on_select: EventHandler<String>,
    #[props(default)] on_navigate: Option<EventHandler<PaletteNavigationIntent>>,
    #[props(default)] placeholder: String,
    #[props(default = 36.0)] row_height: f64,
    #[props(default = 280.0)] viewport_height: f64,
    #[props(default)] class: String,
) -> Element {
    if !open {
        return rsx! {};
    }
    let placeholder_text = if placeholder.is_empty() {
        translate("command-palette-placeholder")
    } else {
        placeholder
    };
    let item_count = items.len();
    let active_idx = if item_count == 0 {
        0
    } else {
        selected_index.min(item_count.saturating_sub(1))
    };
    let empty = rsx! {
        div { class: "px-4 py-8 text-center text-ui-xs text-muted-foreground",
            {translate("command-palette-empty")}
        }
    };
    let highlight_query = query.clone();
    let ime = use_ime_guard();

    rsx! {
        div {
            role: "dialog",
            aria_label: translate("command-palette-label"),
            "data-vmux-command-palette": "",
            class: cn(["w-full max-w-xl overflow-hidden rounded-xl bg-card shadow-lg ring-1 ring-border-subtle", class.as_str()]),
            div { class: "border-b border-border-subtle px-3 py-2",
                input {
                    r#type: "text",
                    value: "{query}",
                    placeholder: "{placeholder_text}",
                    class: "w-full bg-transparent text-sm text-foreground outline-none placeholder:text-muted-foreground",
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ime, true));
                    },
                    oncompositionend: move |_| {
                        let _ = ImeComposition::from((ime, false));
                    },
                    oninput: move |event: FormEvent| on_query_change.call(event.value()),
                    onkeydown: move |event: KeyboardEvent| {
                        if ImeKeyHandled::from((ime, &event)).0 {
                            return;
                        }
                        let Some(handler) = on_navigate else {
                            return;
                        };
                        match event.key() {
                            Key::ArrowDown => {
                                event.prevent_default();
                                handler.call(PaletteNavigationIntent::Next);
                            }
                            Key::ArrowUp => {
                                event.prevent_default();
                                handler.call(PaletteNavigationIntent::Previous);
                            }
                            Key::Enter => {
                                event.prevent_default();
                                handler.call(PaletteNavigationIntent::Confirm);
                            }
                            Key::Escape => {
                                event.prevent_default();
                                handler.call(PaletteNavigationIntent::Dismiss);
                            }
                            _ => {}
                        }
                    },
                }
            }
            VirtualList {
                item_count,
                item_height: row_height,
                viewport_height,
                scroll_to_index: (item_count > 0).then_some(active_idx),
                scroll_align: crate::components::virtual_list::VirtualScrollAlign::Nearest,
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(item) = items.get(vrow.index) else {
                        return rsx! {};
                    };
                    let is_selected = vrow.index == active_idx;
                    let item_id = item.id.clone();
                    let segments = {
                        let text = item.label.as_str();
                        let needle = highlight_query.trim();
                        if text.is_empty() {
                            Vec::new()
                        } else if needle.is_empty() {
                            vec![PaletteMatch {
                                text: text.to_string(),
                                matched: false,
                            }]
                        } else {
                            let source_chars: Vec<char> = text.chars().collect();
                            let lower_source: Vec<char> = source_chars
                                .iter()
                                .map(|ch| ch.to_lowercase().next().unwrap_or(*ch))
                                .collect();
                            let needle_chars: Vec<char> = needle.to_lowercase().chars().collect();
                            if needle_chars.is_empty() || needle_chars.len() > lower_source.len() {
                                vec![PaletteMatch {
                                    text: text.to_string(),
                                    matched: false,
                                }]
                            } else {
                                let mut out = Vec::new();
                                let mut cursor = 0usize;
                                let mut pos = 0usize;
                                while pos + needle_chars.len() <= lower_source.len() {
                                    if lower_source
                                        .get(pos..pos + needle_chars.len())
                                        .is_some_and(|slice| slice == needle_chars.as_slice())
                                    {
                                        if pos > cursor {
                                            out.push(PaletteMatch {
                                                text: source_chars
                                                    .get(cursor..pos)
                                                    .unwrap_or_default()
                                                    .iter()
                                                    .collect(),
                                                matched: false,
                                            });
                                        }
                                        out.push(PaletteMatch {
                                            text: source_chars
                                                .get(pos..pos + needle_chars.len())
                                                .unwrap_or_default()
                                                .iter()
                                                .collect(),
                                            matched: true,
                                        });
                                        pos += needle_chars.len();
                                        cursor = pos;
                                    } else {
                                        pos += 1;
                                    }
                                }
                                if cursor < source_chars.len() {
                                    out.push(PaletteMatch {
                                        text: source_chars
                                            .get(cursor..)
                                            .unwrap_or_default()
                                            .iter()
                                            .collect(),
                                        matched: false,
                                    });
                                }
                                out
                            }
                        }
                    };
                    rsx! {
                        button {
                            r#type: "button",
                            role: "option",
                            aria_selected: is_selected,
                            style: "height: {vrow.height}px;",
                            class: if is_selected {
                                "flex w-full cursor-pointer items-center justify-between bg-primary-subtle px-3 text-left text-ui-xs text-foreground"
                            } else {
                                "flex w-full cursor-pointer items-center justify-between px-3 text-left text-ui-xs text-foreground transition-colors hover:bg-surface-subtle"
                            },
                            onclick: move |_| on_select.call(item_id.clone()),
                            div { class: "flex min-w-0 items-center gap-2",
                                if !item.section.is_empty() {
                                    span { class: "shrink-0 text-[10px] font-medium text-muted-foreground", "{item.section}" }
                                }
                                span { class: "truncate",
                                    for (seg_idx, segment) in segments.into_iter().enumerate() {
                                        if segment.matched {
                                            strong { key: "pm-{seg_idx}", class: "font-semibold text-primary", "{segment.text}" }
                                        } else {
                                            span { key: "pm-{seg_idx}", "{segment.text}" }
                                        }
                                    }
                                }
                            }
                            if let Some(shortcut) = &item.shortcut {
                                kbd { class: "shrink-0 rounded bg-surface-hover px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground", "{shortcut}" }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn PaletteMatchFixture() -> Element {
        rsx! {
            CommandPalette {
                open: true,
                query: "command".to_string(),
                items: vec![CommandPaletteItem {
                    id: "open".into(),
                    label: "Open Command Palette".into(),
                    section: "View".into(),
                    shortcut: None,
                }],
                selected_index: 0,
                on_query_change: move |_| {},
                on_select: move |_| {},
            }
        }
    }

    #[test]
    fn palette_match_splits_case_insensitive_hits() {
        let mut dom = VirtualDom::new(PaletteMatchFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains(">Open </span>"), "{html}");
        assert!(html.contains(">Command</strong>"), "{html}");
        assert!(html.contains("> Palette</span>"), "{html}");
    }
}
