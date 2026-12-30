use dioxus::prelude::*;
use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind};
use vmux_contract::event::{
    FileNotePropertiesToggleRequest, FilePropertyDraftRequest, FilePropertyDraftState,
    FilePropertyEdit,
};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::property_form::TagListEditor;
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::DocumentPropertyInput;
use crate::ui::state::{FileUi, FileUiRevision};

#[component]
pub(in crate::ui) fn NoteProperties(
    properties: Vec<KnowledgeProperty>,
    open: bool,
    drafts: Vec<FilePropertyDraftState>,
) -> Element {
    let document_revision = FileUiRevision::from(FileUi::current()).0;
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
                        let _ = send(&DocumentPropertyInput {
                            revision: document_revision,
                            edit: FilePropertyEdit {
                                original_key: String::new(),
                                key: "tags".to_string(),
                                kind: KnowledgePropertyKind::Tags,
                                values: Vec::new(),
                                remove: false,
                            },
                        });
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
                        let _ = send(&DocumentPropertyInput {
                            revision: document_revision,
                            edit: FilePropertyEdit {
                                original_key: String::new(),
                                key: add_key.clone(),
                                kind: KnowledgePropertyKind::Text,
                                values: vec![String::new()],
                                remove: false,
                            },
                        });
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
    let document_revision = FileUiRevision::from(FileUi::current()).0;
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
                    move |_| {
                        let _ = send(&DocumentPropertyInput {
                            revision: document_revision,
                            edit: FilePropertyEdit {
                                original_key: original_key.clone(),
                                key: property_key.clone(),
                                kind,
                                values: values.clone(),
                                remove: false,
                            },
                        });
                    }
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
                        let _ = send(&DocumentPropertyInput {
                            revision: document_revision,
                            edit: FilePropertyEdit {
                                original_key: key_for_kind.clone(),
                                key: property_key.clone(),
                                kind: next,
                                values: values.clone(),
                                remove: false,
                            },
                        });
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
                    Switch {
                        size: SwitchSize::Sm,
                        checked: Some(scalar.eq_ignore_ascii_case("true")),
                        on_checked_change: {
                            let original_key = original_key.clone();
                            let property_key = key.clone();
                            move |next: bool| {
                                let _ = send(&DocumentPropertyInput {
                                    revision: document_revision,
                                    edit: FilePropertyEdit {
                                        original_key: original_key.clone(),
                                        key: property_key.clone(),
                                        kind,
                                        values: vec![next.to_string()],
                                        remove: false,
                                    },
                                });
                            }
                        },
                    }
                } else if matches!(kind, KnowledgePropertyKind::List | KnowledgePropertyKind::Tags) {
                    TagListEditor {
                        items: values.clone(),
                        draft: Some(item.clone()),
                        prefix: if kind == KnowledgePropertyKind::Tags {
                            "#".to_string()
                        } else {
                            String::new()
                        },
                        placeholder: if kind == KnowledgePropertyKind::Tags {
                            translate("editor-add-tag")
                        } else {
                            translate("editor-add-item")
                        },
                        on_draft_change: Some(EventHandler::new({
                            let draft = draft.clone();
                            move |next: String| {
                                let mut draft = draft.clone();
                                draft.item = next;
                                let _ = send(&FilePropertyDraftRequest { draft });
                            }
                        })),
                        on_add: {
                            let add_key = original_key.clone();
                            let property_key = key.clone();
                            let add_values = values.clone();
                            move |value: String| {
                                let mut next = add_values.clone();
                                if !next.iter().any(|existing| existing.eq_ignore_ascii_case(&value)) {
                                    next.push(value);
                                }
                                let _ = send(&DocumentPropertyInput {
                                    revision: document_revision,
                                    edit: FilePropertyEdit {
                                        original_key: add_key.clone(),
                                        key: property_key.clone(),
                                        kind,
                                        values: next,
                                        remove: false,
                                    },
                                });
                            }
                        },
                        on_remove: {
                            let remove_key = original_key.clone();
                            let property_key = key.clone();
                            let remove_values = values.clone();
                            move |index: usize| {
                                let mut next = remove_values.clone();
                                if index < next.len() {
                                    next.remove(index);
                                    let _ = send(&DocumentPropertyInput {
                                        revision: document_revision,
                                        edit: FilePropertyEdit {
                                            original_key: remove_key.clone(),
                                            key: property_key.clone(),
                                            kind,
                                            values: next,
                                            remove: false,
                                        },
                                    });
                                }
                            }
                        },
                    }
                } else {
                    Input {
                        size: InputSize::Sm,
                        r#type: match kind {
                            KnowledgePropertyKind::Number => "number",
                            KnowledgePropertyKind::Date => "date",
                            _ => "text",
                        },
                        value: "{scalar}",
                        placeholder: if kind == KnowledgePropertyKind::Link { translate("editor-linked-note") } else { translate("editor-property-value") },
                        class: "w-full",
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
                            move |_| {
                                let _ = send(&DocumentPropertyInput {
                                    revision: document_revision,
                                    edit: FilePropertyEdit {
                                        original_key: original_key.clone(),
                                        key: property_key.clone(),
                                        kind,
                                        values: vec![property_scalar.clone()],
                                        remove: false,
                                    },
                                });
                            }
                        },
                    }
                }
            }
            button {
                r#type: "button",
                title: translate("editor-delete-property"),
                class: "invisible shrink-0 rounded p-0.5 text-muted-foreground hover:bg-destructive/10 hover:text-destructive group-hover:visible",
                onclick: move |_| {
                    let _ = send(&DocumentPropertyInput {
                        revision: document_revision,
                        edit: FilePropertyEdit {
                            original_key: key_for_delete.clone(),
                            key: String::new(),
                            kind,
                            values: Vec::new(),
                            remove: true,
                        },
                    });
                },
                LineIconView { icon: LineIcon::X, class: "h-3.5 w-3.5".to_string() }
            }
        }
    }
}
