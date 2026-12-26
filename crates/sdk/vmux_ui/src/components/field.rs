use dioxus::prelude::*;

use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FieldLayout {
    #[default]
    Inline,
    Stacked,
}

#[component]
pub fn FormField(
    label: String,
    #[props(default)] html_for: String,
    #[props(default)] description: Option<String>,
    #[props(default)] hint: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] layout: FieldLayout,
    #[props(default)] required: bool,
    #[props(default)] dirty: bool,
    #[props(default)] touched: bool,
    #[props(default)] disabled: bool,
    #[props(default)] modified: bool,
    #[props(default)] reset_label: String,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let helper = description.or(hint);
    let label_id = (!html_for.is_empty()).then_some(html_for.clone());
    let description_id =
        (!html_for.is_empty() && helper.is_some()).then(|| format!("{html_for}-description"));
    let error_id = (!html_for.is_empty() && error.is_some()).then(|| format!("{html_for}-error"));
    let described_by = match (&description_id, &error_id) {
        (Some(desc), Some(err)) => Some(format!("{desc} {err}")),
        (Some(desc), None) => Some(desc.clone()),
        (None, Some(err)) => Some(err.clone()),
        (None, None) => None,
    };
    let container_class = match layout {
        FieldLayout::Inline => {
            "group/field flex flex-wrap items-center justify-between gap-x-4 gap-y-2 rounded-md py-2.5 first:pt-0 last:pb-0 sm:flex-nowrap sm:gap-6"
        }
        FieldLayout::Stacked => {
            "group/field flex flex-col gap-2 rounded-md py-2.5 first:pt-0 last:pb-0"
        }
    };
    let has_error = error.is_some();
    let is_dirty = dirty || modified;
    let has_reset = is_dirty && !disabled && on_reset.is_some();
    let reset_title = if reset_label.is_empty() {
        translate("common-reset")
    } else {
        reset_label
    };
    let disabled_class = if disabled {
        "pointer-events-none opacity-60"
    } else {
        ""
    };
    rsx! {
        div {
            "data-slot": "form-field",
            "data-invalid": has_error.then_some("true"),
            "data-modified": is_dirty.then_some("true"),
            "data-dirty": is_dirty.then_some("true"),
            "data-touched": touched.then_some("true"),
            "data-required": required.then_some("true"),
            "data-disabled": disabled.then_some("true"),
            aria_invalid: has_error.then_some("true"),
            aria_disabled: disabled.then_some("true"),
            aria_describedby: described_by,
            class: cn([container_class, disabled_class, class.as_str()]),
            div { class: "min-w-0 flex-1",
                div { class: "flex items-center gap-1.5",
                    if let Some(target_id) = label_id {
                        label {
                            r#for: target_id,
                            class: "inline-flex cursor-pointer items-center gap-1 text-ui font-medium text-foreground",
                            "{label}"
                            if required {
                                span { "aria-hidden": "true", class: "text-destructive", "*" }
                            }
                        }
                    } else {
                        span {
                            class: "inline-flex items-center gap-1 text-ui font-medium text-foreground",
                            "{label}"
                            if required {
                                span { "aria-hidden": "true", class: "text-destructive", "*" }
                            }
                        }
                    }
                    if is_dirty {
                        span {
                            aria_hidden: "true",
                            "data-vmux-field-dirty-dot": "",
                            class: "size-1.5 shrink-0 rounded-full bg-primary",
                        }
                    }
                    if has_reset && let Some(handler) = on_reset {
                        button {
                            r#type: "button",
                            title: reset_title.clone(),
                            aria_label: reset_title,
                            class: "inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground/75 transition-colors hover:bg-surface-hover hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30",
                            onclick: move |_| handler.call(()),
                            LineIconView {
                                icon: LineIcon::RotateCcw,
                                class: "size-3".to_string(),
                            }
                        }
                    }
                }
                if let Some(helper) = helper {
                    p {
                        id: description_id,
                        class: "mt-0.5 text-xs leading-relaxed text-muted-foreground",
                        "{helper}"
                    }
                }
                if let Some(error_text) = error {
                    p {
                        id: error_id,
                        role: "alert",
                        class: "mt-1 text-xs font-medium text-destructive",
                        "{error_text}"
                    }
                }
            }
            div {
                class: match layout {
                    FieldLayout::Inline => "max-w-full shrink-0",
                    FieldLayout::Stacked => "w-full min-w-0",
                },
                {children}
            }
        }
    }
}

#[component]
pub fn FieldLabel(
    #[props(default)] html_for: String,
    #[props(default)] required: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let base = cn([
        "inline-flex items-center gap-1 text-ui font-medium text-foreground",
        class.as_str(),
    ]);
    if html_for.is_empty() {
        rsx! {
            span { class: base,
                {children}
                if required {
                    span { "aria-hidden": "true", class: "text-destructive", "*" }
                }
            }
        }
    } else {
        rsx! {
            label { r#for: html_for, class: cn(["cursor-pointer", base.as_str()]),
                {children}
                if required {
                    span { "aria-hidden": "true", class: "text-destructive", "*" }
                }
            }
        }
    }
}

#[component]
pub fn FieldDescription(
    #[props(default)] id: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        p {
            id: (!id.is_empty()).then_some(id),
            class: cn(["mt-0.5 text-xs leading-relaxed text-muted-foreground", class.as_str()]),
            {children}
        }
    }
}

#[component]
pub fn FieldError(
    #[props(default)] id: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        p {
            id: (!id.is_empty()).then_some(id),
            role: "alert",
            class: cn(["mt-1 text-xs font-medium text-destructive", class.as_str()]),
            {children}
        }
    }
}

#[component]
pub fn SettingRow(
    label: String,
    #[props(default)] html_for: String,
    #[props(default)] description: Option<String>,
    #[props(default)] hint: Option<String>,
    #[props(default)] error: Option<String>,
    #[props(default)] layout: FieldLayout,
    #[props(default)] modified: bool,
    #[props(default)] reset_label: String,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        FormField {
            label,
            html_for,
            description,
            hint,
            error,
            layout,
            modified,
            reset_label,
            on_reset,
            class: cn(["py-3", class.as_str()]),
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn FieldDemo() -> Element {
        rsx! {
            SettingRow {
                label: "Font size".to_string(),
                html_for: "font-size".to_string(),
                description: Some("Controls terminal font size in pixels.".to_string()),
                error: Some("Must be between 8 and 48".to_string()),
                modified: true,
                on_reset: move |_| {},
                input { id: "font-size", value: "99" }
            }
        }
    }

    #[test]
    fn form_field_links_label_error_alert_and_reset_action() {
        let mut dom = VirtualDom::new(FieldDemo);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("for=\"font-size\""), "{html}");
        assert!(html.contains("id=\"font-size-description\""), "{html}");
        assert!(html.contains("id=\"font-size-error\""), "{html}");
        assert!(html.contains("role=\"alert\""), "{html}");
        assert!(html.contains("Must be between 8 and 48"), "{html}");
        assert!(html.contains(&translate("common-reset")), "{html}");
    }
}
