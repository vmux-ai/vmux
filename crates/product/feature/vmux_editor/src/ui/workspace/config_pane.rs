use dioxus::prelude::*;
use vmux_contract::event::{
    ConfigEditOp, ConfigFieldEntry, ConfigFieldValue, ConfigFormat, ConfigObjectCard,
    ConfigPathSegment, ConfigSection, FileConfigEdit, FileViewMode, FileViewModeSet,
};
use vmux_ui::components::badge::{Badge, BadgeTone};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::notice::{Notice, NoticeKind};
use vmux_ui::components::property_form::{PropertyRow, PropertySection, TagListEditor};
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::components::textarea::{Textarea, TextareaVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::DocumentConfigInput;

use super::SCROLL_ID;
use super::ToggleButtonClass;
use super::model::WorkspaceState;

#[component]
pub(super) fn EditorViewModeToggle(
    is_markdown: bool,
    is_config: bool,
    git_has_diff: bool,
    view_mode: FileViewMode,
) -> Element {
    let editor_active = view_mode == FileViewMode::Editor
        || (view_mode == FileViewMode::Note && !is_markdown)
        || (view_mode == FileViewMode::Form && !is_config);
    let buttons = [
        (
            is_markdown,
            FileViewMode::Note,
            "editor-rendered-markdown",
            "editor-note",
            view_mode == FileViewMode::Note,
        ),
        (
            is_config,
            FileViewMode::Form,
            "editor-structured-form",
            "editor-form",
            view_mode == FileViewMode::Form,
        ),
        (
            true,
            FileViewMode::Editor,
            "editor-source-editor",
            "editor-editor",
            editor_active,
        ),
        (
            git_has_diff,
            FileViewMode::Diff,
            "editor-git-diff",
            "editor-diff",
            view_mode == FileViewMode::Diff,
        ),
    ];
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5 text-[10px] font-medium",
            for (visible, mode, title_key, label_key, active) in buttons {
                if visible {
                    button {
                        key: "{label_key}",
                        class: <&str>::from(ToggleButtonClass(active)),
                        title: translate(title_key),
                        onclick: move |_| {
                            let _ = send(&FileViewModeSet { mode });
                        },
                        {translate(label_key)}
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn WorkspaceConfigPane(document_revision: u64) -> Element {
    let ws = use_context::<WorkspaceState>();
    let config = (ws.doc.config)();
    let file_name = (ws.doc.doc_title)();
    let Some(event) = config else {
        return rsx! {
            div { id: SCROLL_ID, class: "flex min-h-0 flex-1 items-center justify-center p-8 text-xs text-muted-foreground",
                {translate("editor-config-empty")}
            }
        };
    };
    let format_label = match event.format {
        ConfigFormat::Ron => "RON",
        ConfigFormat::Toml => "TOML",
        ConfigFormat::Json => "JSON",
        ConfigFormat::Yaml => "YAML",
    };

    rsx! {
        div {
            id: SCROLL_ID,
            class: "min-h-0 flex-1 overflow-auto bg-background px-6 pb-28 pt-8 font-sans sm:px-10",
            onkeydown: move |e: KeyboardEvent| e.stop_propagation(),
            div { class: "mx-auto max-w-3xl space-y-6",
                header { class: "flex flex-wrap items-center justify-between gap-3 border-b border-border-subtle pb-4",
                    div { class: "min-w-0",
                        div { class: "flex items-center gap-2",
                            h1 { class: "truncate text-lg font-semibold tracking-tight text-foreground",
                                "{file_name}"
                            }
                            Badge { tone: BadgeTone::Info, "{format_label}" }
                        }
                        if !event.sections.is_empty() {
                            nav { class: "mt-2 flex flex-wrap items-center gap-1.5",
                                for section in &event.sections {
                                    a {
                                        key: "nav-{section.id}",
                                        href: "#cfg-{section.id}",
                                        class: "rounded-full border border-border-subtle bg-card px-2.5 py-0.5 text-[11px] font-medium text-muted-foreground no-underline shadow-xs transition-colors hover:border-border hover:text-foreground",
                                        "{section.title}"
                                    }
                                }
                            }
                        }
                    }
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&FileViewModeSet {
                                mode: FileViewMode::Editor,
                            });
                        },
                        {translate("editor-config-open-code")}
                    }
                }

                if let Some(error) = event.parse_error {
                    Notice {
                        kind: NoticeKind::Warning,
                        message: format!("{} ({error})", translate("editor-config-parse-error")),
                    }
                } else if event.sections.is_empty() {
                    div { class: "rounded-xl border border-border-subtle bg-card px-6 py-10 text-center text-xs text-muted-foreground",
                        {translate("editor-config-empty")}
                    }
                } else {
                    for section in event.sections {
                        ConfigSectionView {
                            key: "{section.id}",
                            section,
                            revision: document_revision,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ConfigSectionView(section: ConfigSection, revision: u64) -> Element {
    let is_list = !section.items.is_empty();
    let count = if is_list {
        section.items.len()
    } else {
        section.fields.len()
    };
    let add_path = section.path.clone();
    let add_actions = if is_list {
        rsx! {
            Button {
                variant: ButtonVariant::Secondary,
                size: ButtonSize::Xs,
                onclick: move |_| {
                    let _ = send(&DocumentConfigInput {
                        revision,
                        edit: FileConfigEdit {
                            path: add_path.clone(),
                            op: ConfigEditOp::DuplicateLastItem,
                        },
                    });
                },
                LineIconView { icon: LineIcon::Plus, class: "size-3".to_string() }
                {translate("editor-config-add-item")}
            }
        }
    } else {
        rsx! {}
    };
    rsx! {
        div { id: "cfg-{section.id}", class: "scroll-mt-8",
            PropertySection {
                title: section.title,
                count: Some(count),
                actions: add_actions,
                for field in section.fields {
                    ConfigFieldRow {
                        key: "{field.key}",
                        field,
                        revision,
                    }
                }
                for card in section.items {
                    ConfigObjectRow {
                        key: "{card.index}:{card.title}",
                        card,
                        list_path: section.path.clone(),
                        revision,
                    }
                }
            }
        }
    }
}

#[component]
fn ConfigObjectRow(
    card: ConfigObjectCard,
    list_path: Vec<ConfigPathSegment>,
    revision: u64,
) -> Element {
    let remove_index = card.index;
    rsx! {
        details { class: "group/item", open: card.index == 0,
            summary { class: "flex cursor-pointer list-none items-center justify-between gap-3 px-4 py-2.5 transition-colors hover:bg-surface-subtle [&::-webkit-details-marker]:hidden",
                div { class: "flex min-w-0 items-center gap-2",
                    LineIconView {
                        icon: LineIcon::ChevronRight,
                        class: "size-3 shrink-0 text-muted-foreground transition-transform group-open/item:rotate-90".to_string(),
                    }
                    span { class: "truncate text-xs font-medium text-foreground", "{card.title}" }
                    if !card.subtitle.is_empty() {
                        span { class: "truncate font-mono text-[11px] text-muted-foreground", "{card.subtitle}" }
                    }
                }
                button {
                    r#type: "button",
                    title: translate("common-delete"),
                    class: "flex h-6 w-6 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground opacity-0 transition-opacity hover:bg-destructive/10 hover:text-destructive group-hover/item:opacity-100 focus-visible:opacity-100",
                    onclick: move |event: MouseEvent| {
                        event.prevent_default();
                        event.stop_propagation();
                        let _ = send(&DocumentConfigInput {
                            revision,
                            edit: FileConfigEdit {
                                path: list_path.clone(),
                                op: ConfigEditOp::RemoveItem(remove_index),
                            },
                        });
                    },
                    LineIconView { icon: LineIcon::Trash, class: "size-3".to_string() }
                }
            }
            div { class: "divide-y divide-border-subtle border-t border-border-subtle bg-background/45",
                for field in card.fields {
                    ConfigFieldRow {
                        key: "{card.index}:{field.key}",
                        field,
                        revision,
                    }
                }
            }
        }
    }
}

#[component]
fn ConfigFieldRow(field: ConfigFieldEntry, revision: u64) -> Element {
    let path = field.path;
    let stacked = matches!(
        field.value,
        ConfigFieldValue::Multiline(_) | ConfigFieldValue::StringList(_)
    );
    let type_badge = match &field.value {
        ConfigFieldValue::Bool(_) => Some("bool"),
        ConfigFieldValue::Integer(_) => Some("int"),
        ConfigFieldValue::Float(_) => Some("float"),
        ConfigFieldValue::StringList(_) => Some("list"),
        ConfigFieldValue::Null => Some("none"),
        ConfigFieldValue::Text(_) | ConfigFieldValue::Multiline(_) => None,
    }
    .map(str::to_string);

    rsx! {
        PropertyRow {
            label: field.key,
            type_badge,
            stacked,
            match field.value {
                ConfigFieldValue::Bool(checked) => rsx! {
                    Switch {
                        size: SwitchSize::Sm,
                        checked: Some(checked),
                        on_checked_change: move |next| {
                            let _ = send(&DocumentConfigInput {
                                revision,
                                edit: FileConfigEdit {
                                    path: path.clone(),
                                    op: ConfigEditOp::SetBool(next),
                                },
                            });
                        },
                    }
                },
                ConfigFieldValue::Integer(num) => rsx! {
                    Input {
                        size: InputSize::Sm,
                        r#type: "number",
                        value: num.to_string(),
                        class: "w-36 font-mono",
                        onchange: move |event: FormEvent| {
                            let _ = send(&DocumentConfigInput {
                                revision,
                                edit: FileConfigEdit {
                                    path: path.clone(),
                                    op: ConfigEditOp::SetNumber(event.value()),
                                },
                            });
                        },
                    }
                },
                ConfigFieldValue::Float(num) => rsx! {
                    Input {
                        size: InputSize::Sm,
                        r#type: "number",
                        value: num,
                        class: "w-36 font-mono",
                        onchange: move |event: FormEvent| {
                            let _ = send(&DocumentConfigInput {
                                revision,
                                edit: FileConfigEdit {
                                    path: path.clone(),
                                    op: ConfigEditOp::SetNumber(event.value()),
                                },
                            });
                        },
                    }
                },
                ConfigFieldValue::Text(text) => rsx! {
                    Input {
                        size: InputSize::Sm,
                        value: text,
                        class: "w-full max-w-md",
                        onchange: move |event: FormEvent| {
                            let _ = send(&DocumentConfigInput {
                                revision,
                                edit: FileConfigEdit {
                                    path: path.clone(),
                                    op: ConfigEditOp::SetText(event.value()),
                                },
                            });
                        },
                    }
                },
                ConfigFieldValue::Multiline(text) => rsx! {
                    Textarea {
                        variant: TextareaVariant::Default,
                        rows: 3,
                        value: text,
                        onchange: move |event: FormEvent| {
                            let _ = send(&DocumentConfigInput {
                                revision,
                                edit: FileConfigEdit {
                                    path: path.clone(),
                                    op: ConfigEditOp::SetText(event.value()),
                                },
                            });
                        },
                    }
                },
                ConfigFieldValue::StringList(items) => {
                    let add_path = path.clone();
                    let remove_path = path;
                    rsx! {
                        TagListEditor {
                            items,
                            placeholder: translate("editor-add-item"),
                            on_add: move |item| {
                                let _ = send(&DocumentConfigInput {
                                    revision,
                                    edit: FileConfigEdit {
                                        path: add_path.clone(),
                                        op: ConfigEditOp::AddListItem(item),
                                    },
                                });
                            },
                            on_remove: move |index| {
                                let _ = send(&DocumentConfigInput {
                                    revision,
                                    edit: FileConfigEdit {
                                        path: remove_path.clone(),
                                        op: ConfigEditOp::RemoveListItem(index),
                                    },
                                });
                            },
                        }
                    }
                }
                ConfigFieldValue::Null => rsx! {
                    span { class: "font-mono text-[11px] text-muted-foreground/70", "None" }
                },
            }
        }
    }
}
