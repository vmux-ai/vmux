use crate::cn::cn;
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

pub use crate::components::field::{
    FieldDescription, FieldError, FieldLabel, FieldLayout, FormField, SettingRow,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormValidationIssue {
    pub field: String,
    pub message: String,
}

impl FormValidationIssue {
    pub fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

#[component]
pub fn FormSection(
    title: String,
    #[props(default)] description: Option<String>,
    #[props(default)] dirty: bool,
    #[props(default)] disabled: bool,
    #[props(default)] error_count: usize,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let unsaved_label = translate("editor-unsaved");
    rsx! {
        fieldset {
            disabled,
            "data-vmux-form-section": "",
            "data-dirty": dirty.then_some("true"),
            "data-error-count": (error_count > 0).then(|| error_count.to_string()),
            class: cn([
                "space-y-3 rounded-xl border border-border-subtle bg-card p-4 text-foreground",
                if disabled { "opacity-65" } else { "" },
                class.as_str(),
            ]),
            div { class: "flex flex-wrap items-start justify-between gap-2 border-b border-border-subtle pb-2.5",
                div { class: "min-w-0 flex-1 space-y-0.5",
                    div { class: "flex items-center gap-2",
                        legend { class: "text-ui font-semibold tracking-tight text-foreground",
                            "{title}"
                        }
                        if dirty {
                            span {
                                "data-vmux-form-section-dirty": "",
                                class: "rounded-full bg-primary-subtle px-2 py-0.5 text-[10px] font-medium text-primary",
                                "{unsaved_label}"
                            }
                        }
                    }
                    if let Some(desc) = description.filter(|text| !text.is_empty()) {
                        p { class: "text-ui-xs text-muted-foreground", "{desc}" }
                    }
                }
                if error_count > 0 {
                    span {
                        role: "status",
                        "data-vmux-form-section-errors": "{error_count}",
                        class: "rounded-full bg-destructive-subtle px-2 py-0.5 font-mono text-[10px] font-semibold text-destructive",
                        "{error_count}"
                    }
                }
            }
            div { class: "divide-y divide-border-subtle", {children} }
        }
    }
}

#[component]
pub fn FormValidationSummary(
    errors: Vec<FormValidationIssue>,
    #[props(default)] title: String,
    #[props(default)] on_select_field: Option<EventHandler<String>>,
    #[props(default)] class: String,
) -> Element {
    if errors.is_empty() {
        return rsx! {};
    }
    let error_count = errors.len();
    let resolved_title = if title.is_empty() {
        translate("common-error")
    } else {
        title
    };
    rsx! {
        div {
            role: "alert",
            aria_live: "assertive",
            "data-vmux-form-validation-summary": "",
            "data-vmux-form-error-count": "{error_count}",
            class: cn([
                "rounded-lg border border-destructive-border bg-destructive-subtle px-3.5 py-2.5 text-ui-xs text-destructive",
                class.as_str(),
            ]),
            div { class: "flex items-center gap-2 font-semibold",
                LineIconView {
                    icon: LineIcon::AlertCircle,
                    class: "size-3.5 shrink-0".to_string(),
                }
                span { "{resolved_title}" }
            }
            ul { class: "mt-1.5 list-disc space-y-1 pl-5",
                for (index, issue) in errors.into_iter().enumerate() {
                    {
                        let field_id = issue.field.clone();
                        rsx! {
                            li { key: "issue-{index}-{issue.field}",
                                if let Some(handler) = on_select_field {
                                    button {
                                        r#type: "button",
                                        "data-vmux-validation-target": "{issue.field}",
                                        class: "cursor-pointer text-left underline decoration-destructive/50 underline-offset-2 hover:decoration-destructive",
                                        onclick: move |_| handler.call(field_id.clone()),
                                        "{issue.message}"
                                    }
                                } else {
                                    span { "{issue.message}" }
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
pub fn FormActions(
    #[props(default)] dirty: bool,
    #[props(default)] submitting: bool,
    #[props(default = true)] valid: bool,
    #[props(default = true)] require_dirty: bool,
    #[props(default)] submit_label: String,
    #[props(default)] reset_label: String,
    #[props(default)] on_submit: Option<EventHandler<()>>,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default = rsx! {})] extra: Element,
    #[props(default)] class: String,
) -> Element {
    let resolved_submit = if submit_label.is_empty() {
        translate("common-save")
    } else {
        submit_label
    };
    let resolved_reset = if reset_label.is_empty() {
        translate("common-reset")
    } else {
        reset_label
    };
    let submit_disabled = !valid || submitting || (require_dirty && !dirty);
    let reset_disabled = !dirty || submitting;
    rsx! {
        div {
            "data-vmux-form-actions": "",
            class: cn(["flex flex-wrap items-center justify-end gap-2", class.as_str()]),
            {extra}
            if let Some(reset_handler) = on_reset {
                Button {
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Ghost,
                    disabled: reset_disabled,
                    "data-vmux-form-reset": "",
                    onclick: move |_| reset_handler.call(()),
                    "{resolved_reset}"
                }
            }
            if let Some(submit_handler) = on_submit {
                Button {
                    r#type: "submit",
                    size: ButtonSize::Sm,
                    variant: ButtonVariant::Primary,
                    loading: submitting,
                    disabled: submit_disabled,
                    "data-vmux-form-submit": "",
                    onclick: move |_| submit_handler.call(()),
                    "{resolved_submit}"
                }
            }
        }
    }
}

#[component]
pub fn FormFooter(
    #[props(default)] dirty: bool,
    #[props(default)] submitting: bool,
    #[props(default = true)] valid: bool,
    #[props(default = true)] require_dirty: bool,
    #[props(default)] submit_label: String,
    #[props(default)] reset_label: String,
    #[props(default)] status_text: Option<String>,
    #[props(default)] on_submit: Option<EventHandler<()>>,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default = rsx! {})] extra: Element,
    #[props(default)] class: String,
) -> Element {
    let resolved_status = status_text.or_else(|| dirty.then(|| translate("editor-unsaved")));
    rsx! {
        div {
            "data-vmux-form-footer": "",
            "data-dirty": dirty.then_some("true"),
            "data-submitting": submitting.then_some("true"),
            class: cn([
                "flex flex-wrap items-center justify-between gap-3 border-t border-border-subtle bg-card/70 px-4 py-2.5",
                class.as_str(),
            ]),
            div { class: "flex min-w-0 items-center gap-2 text-ui-xs text-muted-foreground",
                if dirty {
                    span {
                        aria_hidden: "true",
                        class: "size-1.5 shrink-0 rounded-full bg-primary",
                    }
                }
                if let Some(status) = resolved_status {
                    span { class: "truncate", "{status}" }
                }
            }
            FormActions {
                dirty,
                submitting,
                valid,
                require_dirty,
                submit_label,
                reset_label,
                on_submit,
                on_reset,
                extra,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn FullFormFixture(dirty: bool, submitting: bool, valid: bool) -> Element {
        let issues = if valid {
            Vec::new()
        } else {
            vec![FormValidationIssue::new(
                "endpoint",
                "Endpoint URL is required",
            )]
        };
        rsx! {
            div {
                FormValidationSummary {
                    errors: issues,
                    on_select_field: move |_| {},
                }
                FormSection {
                    title: "Connection".to_string(),
                    description: Some("Configure host transport".to_string()),
                    dirty,
                    error_count: usize::from(!valid),
                    FormField {
                        label: "Endpoint".to_string(),
                        html_for: "endpoint".to_string(),
                        required: true,
                        dirty,
                        touched: true,
                        error: (!valid).then(|| "Endpoint URL is required".to_string()),
                        input { id: "endpoint", value: "" }
                    }
                }
                FormFooter {
                    dirty,
                    submitting,
                    valid,
                    on_submit: move |_| {},
                    on_reset: move |_| {},
                }
            }
        }
    }

    #[test]
    fn form_field_and_summary_expose_aria_invalid_dirty_and_validation_alert() {
        let mut dom = VirtualDom::new_with_props(
            FullFormFixture,
            FullFormFixtureProps {
                dirty: true,
                submitting: false,
                valid: false,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-form-validation-summary"), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(html.contains("aria-live=\"assertive\""), "{html}");
        assert!(
            html.contains("data-vmux-validation-target=\"endpoint\""),
            "{html}"
        );
        assert!(html.contains("aria-invalid=\"true\""), "{html}");
        assert!(html.contains("data-dirty=\"true\""), "{html}");
        assert!(html.contains("data-touched=\"true\""), "{html}");
        assert!(html.contains("data-required=\"true\""), "{html}");
        assert!(
            html.contains("aria-describedby=\"endpoint-error\""),
            "{html}"
        );
        assert!(
            html.contains("data-vmux-form-section-errors=\"1\""),
            "{html}"
        );
    }

    #[test]
    fn form_footer_disables_submit_when_clean_and_marks_busy_when_submitting() {
        let mut clean_dom = VirtualDom::new_with_props(
            FullFormFixture,
            FullFormFixtureProps {
                dirty: false,
                submitting: false,
                valid: true,
            },
        );
        clean_dom.rebuild_in_place();
        let clean_html = dioxus_ssr::render(&clean_dom);
        assert!(
            !clean_html.contains("data-vmux-form-validation-summary"),
            "{clean_html}"
        );
        assert!(clean_html.contains("data-vmux-form-submit"), "{clean_html}");
        assert!(clean_html.contains("disabled"), "{clean_html}");

        let mut busy_dom = VirtualDom::new_with_props(
            FullFormFixture,
            FullFormFixtureProps {
                dirty: true,
                submitting: true,
                valid: true,
            },
        );
        busy_dom.rebuild_in_place();
        let busy_html = dioxus_ssr::render(&busy_dom);
        assert!(
            busy_html.contains("data-submitting=\"true\""),
            "{busy_html}"
        );
        assert!(busy_html.contains("aria-busy=\"true\""), "{busy_html}");
    }
}
