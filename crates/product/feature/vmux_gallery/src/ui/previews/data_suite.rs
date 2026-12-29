use crate::{
    GalleryCheckedRequest, GalleryClickRequest, GalleryDialogRequest, GalleryTextRequest,
    GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::code_view::{CodeLine, CodeSpan, CodeTokenTone, CodeView};
use vmux_ui::components::confirm_dialog::ConfirmDialog;
use vmux_ui::components::diff_view::{
    DiffFileSection, DiffHunk, DiffLine, DiffLineKind, DiffView, DiffViewMode,
};
use vmux_ui::components::form_field::{
    FieldLayout, FormField, FormFooter, FormSection, FormValidationIssue, FormValidationSummary,
};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::toast_host::{ToastHost, ToastItem, ToastPosition, ToastTone};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

#[component]
pub(crate) fn DataSuitePreview(state: GalleryUiState) -> Element {
    let disabled = state.disabled;
    rsx! {
        fieldset { disabled, class: "mx-auto w-full max-w-3xl space-y-6",
            match state.story {
                Story::ToastHost => rsx! { ToastHostShowcase { state } },
                Story::ConfirmDialog => rsx! { ConfirmDialogShowcase { state } },
                Story::FormSection => rsx! { FormSectionShowcase { state } },
                Story::CodeView => rsx! { CodeViewShowcase { state } },
                Story::DiffView => rsx! { DiffViewShowcase { state } },
                _ => rsx! {},
            }
        }
    }
}

#[component]
fn ToastHostShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let position = match state.choice.as_str() {
        "two" => ToastPosition::TopRight,
        "three" => ToastPosition::BottomCenter,
        _ => ToastPosition::BottomRight,
    };
    let mut items = vec![
        ToastItem {
            id: "sync-ok".into(),
            title: "Workspace synced".into(),
            detail: Some("4 files mirrored cleanly".into()),
            tone: ToastTone::Success,
            action_label: Some("Undo".into()),
        },
        ToastItem {
            id: "warn-cache".into(),
            title: "Build cache warming".into(),
            detail: Some("Background index in progress".into()),
            tone: ToastTone::Warning,
            action_label: None,
        },
    ];
    if state.checked {
        items.push(ToastItem {
            id: "err-remote".into(),
            title: "Remote push rejected".into(),
            detail: Some("Fetch latest commits before retrying".into()),
            tone: ToastTone::Error,
            action_label: Some("Retry".into()),
        });
    }

    rsx! {
        div { class: "relative min-h-56 overflow-hidden rounded-lg border border-border/60 bg-card/50 p-4",
            p { class: "text-ui-xs text-muted-foreground",
                "ToastHost renders stacked notifications with tone semantics and keyboard escape dismissal."
            }
            ToastHost {
                items,
                position,
                max_visible: 3,
                class: "static! max-w-full pt-4".to_string(),
                on_dismiss: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("ToastHost.dismiss:{id}"),
                    });
                },
                on_action: move |id| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("ToastHost.action:{id}"),
                    });
                },
            }
        }
    }
}

#[component]
fn ConfirmDialogShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let destructive = !state.checked;

    rsx! {
        div { class: "space-y-3",
            Button {
                variant: if destructive { ButtonVariant::Destructive } else { ButtonVariant::Primary },
                size: ButtonSize::Sm,
                onclick: move |_| {
                    let _ = send(&GalleryDialogRequest {
                        revision,
                        open: true,
                    });
                },
                {translate("common-confirm")}
            }
            ConfirmDialog {
                open: state.dialog_open,
                title: if destructive {
                    "Delete branch".to_string()
                } else {
                    "Publish release".to_string()
                },
                description: if destructive {
                    "This removes local refs and cannot be undone.".to_string()
                } else {
                    "Publish the verified release artifacts now.".to_string()
                },
                destructive,
                on_confirm: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "ConfirmDialog.confirm".into(),
                    });
                    let _ = send(&GalleryDialogRequest {
                        revision,
                        open: false,
                    });
                },
                on_cancel: move |_| {
                    let _ = send(&GalleryDialogRequest {
                        revision,
                        open: false,
                    });
                },
            }
        }
    }
}

#[component]
fn FormSectionShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let name_invalid = state.text.trim().is_empty();
    let issues = if name_invalid {
        vec![FormValidationIssue {
            field: "workspace-slug".into(),
            message: "Workspace slug is required".into(),
        }]
    } else {
        Vec::new()
    };

    rsx! {
        div { class: "space-y-4",
            FormValidationSummary {
                errors: issues.clone(),
                on_select_field: move |field| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: format!("FormValidationSummary.select:{field}"),
                    });
                },
            }
            FormSection {
                title: "Workspace settings".to_string(),
                description: Some("Configure repository identity and default sync behavior.".to_string()),
                dirty: state.checked || !state.text.is_empty(),
                disabled: state.disabled,
                error_count: issues.len(),
                FormField {
                    label: "Workspace slug".to_string(),
                    html_for: "workspace-slug".to_string(),
                    description: Some("Lowercase letters, numbers, and hyphens.".to_string()),
                    error: name_invalid.then(|| "Required before saving".to_string()),
                    layout: FieldLayout::Stacked,
                    required: true,
                    dirty: !state.text.is_empty(),
                    on_reset: move |_| {
                        let _ = send(&GalleryTextRequest {
                            revision,
                            text: String::new(),
                        });
                    },
                    Input {
                        id: "workspace-slug",
                        size: InputSize::Sm,
                        value: state.text.clone(),
                        placeholder: "vmux-workspace",
                        oninput: move |event: FormEvent| {
                            let _ = send(&GalleryTextRequest {
                                revision,
                                text: event.value(),
                            });
                        },
                    }
                }
            }
            FormFooter {
                dirty: state.checked || !state.text.is_empty(),
                valid: !name_invalid,
                submitting: state.running,
                on_reset: move |_| {
                    let _ = send(&GalleryTextRequest {
                        revision,
                        text: String::new(),
                    });
                    let _ = send(&GalleryCheckedRequest {
                        revision,
                        checked: false,
                    });
                },
                on_submit: move |_| {
                    let _ = send(&GalleryClickRequest {
                        revision,
                        label: "FormFooter.submit".into(),
                    });
                },
            }
        }
    }
}

#[component]
fn CodeViewShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let lines = vec![
        CodeLine::from((
            1,
            vec![
                CodeSpan::from(("pub fn ", CodeTokenTone::Keyword)),
                CodeSpan::from(("register_plugins", CodeTokenTone::Function)),
                CodeSpan::from(("(app: &mut ", CodeTokenTone::Punctuation)),
                CodeSpan::from(("App", CodeTokenTone::Type)),
                CodeSpan::from((") {", CodeTokenTone::Punctuation)),
            ],
        )),
        CodeLine::from((
            2,
            vec![
                CodeSpan::from("    app."),
                CodeSpan::from(("add_plugins", CodeTokenTone::Function)),
                CodeSpan::from(("((", CodeTokenTone::Punctuation)),
                CodeSpan::from(("ToastPlugin", CodeTokenTone::Type)),
                CodeSpan::from((", ", CodeTokenTone::Punctuation)),
                CodeSpan::from(("ShortcutPlugin", CodeTokenTone::Type)),
                CodeSpan::from(("));", CodeTokenTone::Punctuation)),
            ],
        )),
        CodeLine::from((
            3,
            vec![
                CodeSpan::from("    let limit = "),
                CodeSpan::from(("64", CodeTokenTone::Number)),
                CodeSpan::from((";", CodeTokenTone::Punctuation)),
            ],
        )),
        CodeLine::from((4, vec![CodeSpan::from(("}", CodeTokenTone::Punctuation))])),
    ];

    rsx! {
        CodeView {
            title: "crates/sdk/vmux_ui/src/lib.rs".to_string(),
            language: "rust".to_string(),
            lines,
            highlighted_lines: if state.checked { vec![2] } else { Vec::new() },
            show_line_numbers: true,
            show_copy: true,
            virtualized: !state.checked,
            viewport_height: 220.0,
            on_line_click: move |line| {
                let _ = send(&GalleryClickRequest {
                    revision,
                    label: format!("CodeView.line:{line}"),
                });
            },
        }
    }
}

#[component]
fn DiffViewShowcase(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let mode = if state.checked {
        DiffViewMode::Split
    } else {
        DiffViewMode::Unified
    };
    let files = vec![
        DiffFileSection {
            path: "crates/product/feature/vmux_tasks/src/ui.rs".into(),
            old_path: None,
            status_label: Some("M".into()),
            collapsed: false,
            hunks: vec![DiffHunk {
                header: "@@ -142,4 +142,5 @@ fn Page()".into(),
                lines: vec![
                    DiffLine {
                        kind: DiffLineKind::Context,
                        old_line: Some(142),
                        new_line: Some(142),
                        content: "PageBreadcrumbs { state: current.address.clone() }".into(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Deleted,
                        old_line: Some(143),
                        new_line: None,
                        content: "div { class: \"text-destructive\", \"{error}\" }".into(),
                    },
                    DiffLine {
                        kind: DiffLineKind::Added,
                        old_line: None,
                        new_line: Some(143),
                        content: "NoticeBanner { tone: NoticeTone::Error, title: error }".into(),
                    },
                ],
            }],
            lines: Vec::new(),
        },
        DiffFileSection {
            path: "crates/sdk/vmux_git/src/ui/empty.rs".into(),
            old_path: None,
            status_label: Some("M".into()),
            collapsed: state.checked,
            hunks: Vec::new(),
            lines: vec![DiffLine {
                kind: DiffLineKind::Added,
                old_line: None,
                new_line: Some(18),
                content: "EmptyState { title: state.title(), icon: Some(state.icon()) }".into(),
            }],
        },
    ];

    rsx! {
        DiffView {
            title: "Wave 3 UI Dogfood".to_string(),
            files,
            mode,
            viewport_height: 220.0,
            on_mode_change: move |next| {
                let _ = send(&GalleryCheckedRequest {
                    revision,
                    checked: next == DiffViewMode::Split,
                });
            },
            on_toggle_file: move |path| {
                let _ = send(&GalleryClickRequest {
                    revision,
                    label: format!("DiffView.toggle:{path}"),
                });
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn data_suite_preview_renders_all_five_primitives() {
        for (story, expected_marker, open_dialog) in [
            (Story::ToastHost, "data-vmux-toast-host", false),
            (Story::ConfirmDialog, "data-vmux-confirm-dialog", true),
            (Story::FormSection, "data-vmux-form-section", false),
            (Story::CodeView, "data-vmux-code-view", false),
            (Story::DiffView, "data-vmux-diff-view", false),
        ] {
            let state = GalleryUiState {
                story,
                checked: true,
                dialog_open: open_dialog,
                ..Default::default()
            };
            let mut dom =
                VirtualDom::new_with_props(DataSuitePreview, DataSuitePreviewProps { state });
            dom.rebuild_in_place();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(expected_marker),
                "expected {expected_marker} for {story:?}, got: {html}"
            );
        }
    }
}
