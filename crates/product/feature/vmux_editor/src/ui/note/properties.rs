use dioxus::prelude::*;
use vmux_ecs::event::{
    FileNotePropertiesToggleRequest, FilePropertyDraftRequest, FilePropertyDraftState,
    FilePropertyEdit,
};
use vmux_knowledge::{KnowledgeProperty, KnowledgePropertyKind};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};
use vmux_ui::ime::use_ime_guard;

use crate::event::DocumentPropertyInput;

impl DocumentPropertyInput {
    fn submit(
        revision: u64,
        original_key: String,
        key: String,
        kind: KnowledgePropertyKind,
        values: Vec<String>,
        remove: bool,
    ) {
        let _ = send(&DocumentPropertyInput {
            revision,
            edit: FilePropertyEdit {
                original_key,
                key,
                kind,
                values,
                remove,
            },
        });
    }
}

#[component]
pub(in crate::ui) fn NoteProperties(
    properties: Vec<KnowledgeProperty>,
    open: bool,
    drafts: Vec<FilePropertyDraftState>,
) -> Element {
    let document_revision = crate::ui::state::FileUi::current().use_revision();
    let document_revision = document_revision();
    let has_tags = properties
        .iter()
        .any(|property| property.kind == KnowledgePropertyKind::Tags);
    let add_key = {
        let mut suffix = 1;
        loop {
            let candidate = if suffix == 1 {
                "property".to_string()
            } else {
                format!("property-{suffix}")
            };
            if !properties
                .iter()
                .any(|property| property.key.eq_ignore_ascii_case(&candidate))
            {
                break candidate;
            }
            suffix += 1;
        }
    };
    let shell_class = if open || !properties.is_empty() {
        "group/props mb-5 rounded-xl border border-border/60 bg-card/45 transition-colors"
    } else {
        "group/props mb-4 rounded-lg transition-colors hover:bg-foreground/[0.025]"
    };
    let bar_class = if open || !properties.is_empty() {
        "flex h-8 items-center gap-2 px-3"
    } else {
        "flex h-7 items-center gap-2 px-1 opacity-55 transition-opacity group-hover/props:opacity-100"
    };
    rsx! {
        div { class: "{shell_class}",
            div { class: "{bar_class}",
                button {
                    r#type: "button",
                    class: "flex min-w-0 flex-1 items-center gap-1.5 text-left text-[11px] font-medium text-muted-foreground hover:text-foreground",
                    onclick: move |_| {
                        let _ = send(&FileNotePropertiesToggleRequest);
                    },
                    LineIconView { icon: LineIcon::ChevronRight, class: if open { "h-3 w-3 rotate-90 transition-transform" } else { "h-3 w-3 transition-transform" } }
                    span { {translate("editor-properties")} }
                    if !properties.is_empty() {
                        span { class: "font-mono text-[10px] tabular-nums text-muted-foreground/60", "{properties.len()}" }
                    }
                }
                button {
                    r#type: "button",
                    title: translate("editor-add-tags"),
                    disabled: has_tags,
                    class: if has_tags { "rounded-md px-1 text-xs text-muted-foreground/30" } else { "rounded-md px-1.5 text-xs text-muted-foreground/70 opacity-0 transition-opacity group-hover/props:opacity-100 hover:bg-foreground/[0.06] hover:text-foreground focus-visible:opacity-100" },
                    onclick: move |_| {
                        if !open {
                            let _ = send(&FileNotePropertiesToggleRequest);
                        }
                        DocumentPropertyInput::submit(document_revision,
                            String::new(),
                            "tags".to_string(),
                            KnowledgePropertyKind::Tags,
                            Vec::new(),
                            false,
                        );
                    },
                    "#"
                }
                button {
                    r#type: "button",
                    title: translate("editor-add-property"),
                    class: "rounded-md p-1 text-muted-foreground/70 opacity-0 transition-opacity group-hover/props:opacity-100 hover:bg-foreground/[0.06] hover:text-foreground focus-visible:opacity-100",
                    onclick: move |_| {
                        if !open {
                            let _ = send(&FileNotePropertiesToggleRequest);
                        }
                        DocumentPropertyInput::submit(document_revision,
                            String::new(),
                            add_key.clone(),
                            KnowledgePropertyKind::Text,
                            vec![String::new()],
                            false,
                        );
                    },
                    LineIconView { icon: LineIcon::Plus, class: "h-3 w-3".to_string() }
                }
            }
            if open {
                div { class: "border-t border-border/50 px-1 py-1",
                    if properties.is_empty() {
                        div { class: "px-3 py-2 text-xs text-muted-foreground", {translate("editor-no-properties")} }
                    }
                    for property in properties {
                        {
                            let draft = drafts
                                .iter()
                                .find(|draft| draft.original_key == property.key)
                                .cloned();
                            rsx! {
                                NotePropertyRow {
                                    key: "{property.key}:{property.kind:?}:{property.values:?}",
                                    property,
                                    draft,
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn NotePropertyRow(property: KnowledgeProperty, draft: Option<FilePropertyDraftState>) -> Element {
    let document_revision = crate::ui::state::FileUi::current().use_revision();
    let document_revision = document_revision();
    let original_key = property.key.clone();
    let kind = property.kind;
    let draft = draft.unwrap_or_else(|| FilePropertyDraftState {
        original_key: original_key.clone(),
        key: property.key.clone(),
        scalar: property.values.first().cloned().unwrap_or_default(),
        item: String::new(),
    });
    let key = draft.key.clone();
    let scalar = draft.scalar.clone();
    let item = draft.item.clone();
    let ime = use_ime_guard();
    let values = property.values.clone();
    let key_for_kind = original_key.clone();
    let key_for_delete = original_key.clone();
    rsx! {
        div { class: "group flex min-h-9 items-start gap-2 rounded-lg px-2 py-1.5 hover:bg-foreground/[0.035]",
            input {
                value: "{key}",
                class: "w-28 shrink-0 bg-transparent text-xs font-medium text-foreground/65 outline-none focus:text-foreground",
                oninput: {
                    let draft = draft.clone();
                    move |event: FormEvent| {
                        let mut draft = draft.clone();
                        draft.key = event.value();
                        let _ = send(&FilePropertyDraftRequest {
                            draft,
                        });
                    }
                },
                onblur: {
                    let original_key = original_key.clone();
                    let property_key = key.clone();
                    let values = values.clone();
                    move |_| DocumentPropertyInput::submit(document_revision, original_key.clone(), property_key.clone(), kind, values.clone(), false)
                },
            }
            button {
                r#type: "button",
                title: translate("editor-change-property-type"),
                class: "shrink-0 rounded-md bg-foreground/[0.05] px-1.5 py-0.5 text-[9px] uppercase tracking-wide text-muted-foreground hover:bg-foreground/10 hover:text-foreground",
                onclick: {
                    let values = values.clone();
                    let property_key = key.clone();
                    move |_| {
                        let next = match kind {
                            KnowledgePropertyKind::Text => KnowledgePropertyKind::Number,
                            KnowledgePropertyKind::Number => KnowledgePropertyKind::Checkbox,
                            KnowledgePropertyKind::Checkbox => KnowledgePropertyKind::Date,
                            KnowledgePropertyKind::Date => KnowledgePropertyKind::List,
                            KnowledgePropertyKind::List => KnowledgePropertyKind::Link,
                            KnowledgePropertyKind::Link => KnowledgePropertyKind::Tags,
                            KnowledgePropertyKind::Tags => KnowledgePropertyKind::Text,
                        };
                        DocumentPropertyInput::submit(document_revision, key_for_kind.clone(), property_key.clone(), next, values.clone(), false);
                    }
                },
                {match kind {
                    KnowledgePropertyKind::Text => translate("editor-property-kind-text"),
                    KnowledgePropertyKind::Number => translate("editor-property-kind-number"),
                    KnowledgePropertyKind::Checkbox => translate("editor-property-kind-checkbox"),
                    KnowledgePropertyKind::Date => translate("editor-property-kind-date"),
                    KnowledgePropertyKind::List => translate("editor-property-kind-list"),
                    KnowledgePropertyKind::Link => translate("editor-property-kind-link"),
                    KnowledgePropertyKind::Tags => translate("editor-property-kind-tags"),
                }}
            }
            div { class: "min-w-0 flex-1",
                if kind == KnowledgePropertyKind::Checkbox {
                    button {
                        r#type: "button",
                        class: if scalar.eq_ignore_ascii_case("true") { "flex h-5 w-9 items-center justify-end rounded-full bg-primary px-0.5" } else { "flex h-5 w-9 items-center justify-start rounded-full bg-foreground/15 px-0.5" },
                        onclick: {
                            let original_key = original_key.clone();
                            let property_key = key.clone();
                            let checkbox_scalar = scalar.clone();
                            move |_| {
                                let next = (!checkbox_scalar.eq_ignore_ascii_case("true")).to_string();
                                DocumentPropertyInput::submit(document_revision, original_key.clone(), property_key.clone(), kind, vec![next], false);
                            }
                        },
                        span { class: "h-4 w-4 rounded-full bg-background shadow-sm" }
                    }
                } else if matches!(kind, KnowledgePropertyKind::List | KnowledgePropertyKind::Tags) {
                    div { class: "flex flex-wrap items-center gap-1",
                        for (index, value) in values.iter().enumerate() {
                            {
                                let remove_key = original_key.clone();
                                let property_key = key.clone();
                                let remove_values = values.clone();
                                rsx! {
                                    button {
                                        key: "{index}:{value}",
                                        r#type: "button",
                                        title: translate("common-remove"),
                                        class: if kind == KnowledgePropertyKind::Tags { "rounded-full bg-foreground/[0.065] px-2 py-0.5 text-[11px] font-medium text-foreground/80 hover:bg-destructive/10 hover:text-destructive" } else { "rounded-md bg-foreground/[0.05] px-2 py-0.5 text-[11px] text-foreground/75 hover:bg-destructive/10 hover:text-destructive" },
                                        onclick: move |_| {
                                            let mut next = remove_values.clone();
                                            next.remove(index);
                                            DocumentPropertyInput::submit(document_revision, remove_key.clone(), property_key.clone(), kind, next, false);
                                        },
                                        if kind == KnowledgePropertyKind::Tags { "#" }
                                        "{value}"
                                    }
                                }
                            }
                        }
                        input {
                            value: "{item}",
                            placeholder: if kind == KnowledgePropertyKind::Tags { translate("editor-add-tag") } else { translate("editor-add-item") },
                            class: "min-w-20 flex-1 bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground/60",
                            oninput: {
                                let draft = draft.clone();
                                move |event: FormEvent| {
                                    let mut draft = draft.clone();
                                    draft.item = event.value();
                                    let _ = send(&FilePropertyDraftRequest {
                                        draft,
                                    });
                                }
                            },
                            oncompositionstart: move |_| ime.start(),
                            oncompositionend: move |_| ime.commit(),
                            onkeydown: {
                                let add_key = original_key.clone();
                                let property_key = key.clone();
                                let draft_item = item.clone();
                                let add_values = values.clone();
                                move |event: Event<KeyboardData>| {
                                    if ime.swallows(&event) {
                                        return;
                                    }
                                    if event.key() != Key::Enter {
                                        return;
                                    }
                                    event.prevent_default();
                                    let value = draft_item.trim().trim_start_matches('#').to_string();
                                    if value.is_empty() {
                                        return;
                                    }
                                    let mut next = add_values.clone();
                                    if !next.iter().any(|existing| existing.eq_ignore_ascii_case(&value)) {
                                        next.push(value);
                                    }
                                    DocumentPropertyInput::submit(document_revision, add_key.clone(), property_key.clone(), kind, next, false);
                                }
                            },
                        }
                    }
                } else {
                    input {
                        r#type: match kind {
                            KnowledgePropertyKind::Number => "number",
                            KnowledgePropertyKind::Date => "date",
                            _ => "text",
                        },
                        value: "{scalar}",
                        placeholder: if kind == KnowledgePropertyKind::Link { translate("editor-linked-note") } else { translate("editor-property-value") },
                        class: "w-full bg-transparent text-xs text-foreground outline-none placeholder:text-muted-foreground/60",
                        oninput: {
                            let draft = draft.clone();
                            move |event: FormEvent| {
                                let mut draft = draft.clone();
                                draft.scalar = event.value();
                                let _ = send(&FilePropertyDraftRequest {
                                    draft,
                                });
                            }
                        },
                        onblur: {
                            let original_key = original_key.clone();
                            let property_key = key.clone();
                            let property_scalar = scalar.clone();
                            move |_| DocumentPropertyInput::submit(document_revision, original_key.clone(), property_key.clone(), kind, vec![property_scalar.clone()], false)
                        },
                    }
                }
            }
            button {
                r#type: "button",
                title: translate("editor-delete-property"),
                class: "invisible shrink-0 rounded p-0.5 text-muted-foreground hover:bg-destructive/10 hover:text-destructive group-hover:visible",
                onclick: move |_| DocumentPropertyInput::submit(document_revision, key_for_delete.clone(), String::new(), kind, Vec::new(), true),
                LineIconView { icon: LineIcon::X, class: "h-3.5 w-3.5".to_string() }
            }
        }
    }
}
